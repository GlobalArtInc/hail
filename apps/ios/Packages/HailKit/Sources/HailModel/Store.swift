import Observation

@MainActor
@Observable
public final class Store {
    public enum Outcome: Equatable, Sendable {
        case applied
        case ignoredUnknownSlice
        case droppedStale
        case droppedAwaitingSnapshot
        case gap
        case noticeDelivered
    }

    public private(set) var state: WireState?
    public private(set) var lastRev: UInt64 = 0
    public private(set) var failure: CoreFailure?

    @ObservationIgnored public let notices: AsyncStream<WireNotice>
    @ObservationIgnored private let noticeSink: AsyncStream<WireNotice>.Continuation
    @ObservationIgnored private let backend: any CoreBackend
    @ObservationIgnored private var awaitingSnapshot = false
    @ObservationIgnored private var pump: Task<Void, Never>?

    public init(backend: any CoreBackend) {
        self.backend = backend
        let (stream, sink) = AsyncStream.makeStream(
            of: WireNotice.self, bufferingPolicy: .bufferingNewest(64))
        self.notices = stream
        self.noticeSink = sink
    }

    public func start() async throws(CoreFailure) {
        guard pump == nil else {
            return
        }
        failure = nil
        do {
            try await backend.start()
            let stream = try await backend.subscribe()
            pump = Task { [self] in
                await run(stream)
            }
        } catch {
            failure = error
            throw error
        }
    }

    public func stop() async {
        pump?.cancel()
        pump = nil
        noticeSink.finish()
        await backend.shutdown()
    }

    public func execute(_ request: Request) async throws(CoreFailure) -> JSONValue {
        try await backend.execute(request)
    }

    public func waitForStreamEnd() async {
        await pump?.value
    }

    @discardableResult
    public func apply(_ message: Message) -> Outcome {
        switch message {
        case .snapshot(let rev, let snapshot):
            state = snapshot
            lastRev = rev
            awaitingSnapshot = false
            failure = nil
            return .applied
        case .notice(_, let notice):
            noticeSink.yield(notice)
            return .noticeDelivered
        case .slice(let rev, let slice):
            if awaitingSnapshot {
                return .droppedAwaitingSnapshot
            }
            guard var current = state else {
                return beginResync()
            }
            if rev <= lastRev {
                return .droppedStale
            }
            if rev > lastRev + 1 {
                return beginResync()
            }
            lastRev = rev
            if case .unknown = slice {
                return .ignoredUnknownSlice
            }
            slice.apply(to: &current)
            state = current
            return .applied
        }
    }

    private func beginResync() -> Outcome {
        awaitingSnapshot = true
        return .gap
    }

    private enum Step {
        case keep
        case resubscribe
        case halt
    }

    private func ingest(_ raw: String) -> Step {
        let message: Message
        do {
            message = try Message(json: raw)
        } catch {
            failure = .invalidResponse
            if awaitingSnapshot {
                return .halt
            }
            awaitingSnapshot = true
            return .resubscribe
        }
        return apply(message) == .gap ? .resubscribe : .keep
    }

    private func run(_ first: AsyncStream<String>) async {
        var stream = first
        while true {
            var step = Step.keep
            for await raw in stream {
                step = ingest(raw)
                if step != .keep {
                    break
                }
            }
            if Task.isCancelled {
                return
            }
            switch step {
            case .keep:
                failure = .streamEnded
                return
            case .halt:
                return
            case .resubscribe:
                do {
                    stream = try await backend.subscribe()
                } catch {
                    failure = error
                    return
                }
            }
        }
    }
}
