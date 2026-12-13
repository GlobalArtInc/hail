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

    @ObservationIgnored private let backend: any CoreBackend
    @ObservationIgnored private var noticeSinks: [UInt64: AsyncStream<WireNotice>.Continuation] =
        [:]
    @ObservationIgnored private var nextNoticeSink: UInt64 = 0
    @ObservationIgnored private var stateSinks: [UInt64: AsyncStream<WireState>.Continuation] = [:]
    @ObservationIgnored private var nextStateSink: UInt64 = 0
    @ObservationIgnored private var revKnown = false
    @ObservationIgnored private var awaitingSnapshot = false
    @ObservationIgnored private var starting = false
    @ObservationIgnored private var backendStarted = false
    @ObservationIgnored private var epoch: UInt64 = 0
    @ObservationIgnored private var pump: Task<Void, Never>?
    @ObservationIgnored private var lifecycle: Task<Void, Never>?

    public init(backend: any CoreBackend) {
        self.backend = backend
    }

    deinit {
        pump?.cancel()
        for sink in noticeSinks.values {
            sink.finish()
        }
        for sink in stateSinks.values {
            sink.finish()
        }
    }

    public func makeStates() -> AsyncStream<WireState> {
        let (stream, sink) = AsyncStream.makeStream(
            of: WireState.self, bufferingPolicy: .unbounded)
        let id = nextStateSink
        nextStateSink &+= 1
        stateSinks[id] = sink
        sink.onTermination = { [weak self] _ in
            Task { @MainActor [self] in
                self?.forgetStates(id)
            }
        }
        if let state {
            sink.yield(state)
        }
        return stream
    }

    public func makeNotices() -> AsyncStream<WireNotice> {
        let (stream, sink) = AsyncStream.makeStream(
            of: WireNotice.self, bufferingPolicy: .bufferingNewest(64))
        let id = nextNoticeSink
        nextNoticeSink &+= 1
        noticeSinks[id] = sink
        sink.onTermination = { [weak self] _ in
            Task { @MainActor [self] in
                self?.forgetNotices(id)
            }
        }
        return stream
    }

    public func start() async throws(CoreFailure) {
        guard !starting, pump == nil else {
            return
        }
        starting = true
        epoch &+= 1
        let current = epoch
        failure = nil
        let opened = await serially { [weak self] () -> Result<AsyncStream<String>, CoreFailure> in
            guard let self else {
                return .failure(.code(.cancelled))
            }
            return await self.open(epoch: current)
        }
        do throws(CoreFailure) {
            let stream = try opened.get()
            try ensureCurrent(current)
            starting = false
            revKnown = false
            awaitingSnapshot = false
            launch(stream, epoch: current)
        } catch {
            if epoch == current {
                starting = false
                failure = error
            }
            throw error
        }
    }

    public func stop() async {
        epoch &+= 1
        starting = false
        pump?.cancel()
        pump = nil
        await serially { [weak self, backend] in
            await backend.shutdown()
            self?.backendStarted = false
        }
    }

    public func execute(_ request: Request) async throws(CoreFailure) -> JSONValue {
        try await backend.execute(request)
    }

    public func waitForStreamEnd() async {
        await pump?.value
    }

    @discardableResult
    public func apply(_ message: Message) -> Outcome {
        if awaitingSnapshot {
            guard case .snapshot(let rev, let snapshot) = message else {
                return .droppedAwaitingSnapshot
            }
            return take(snapshot, rev: rev)
        }
        if revKnown, message.rev <= lastRev {
            return .droppedStale
        }
        switch message {
        case .snapshot(let rev, let snapshot):
            return take(snapshot, rev: rev)
        case .notice(let rev, let notice):
            guard follows(rev) else {
                return beginResync()
            }
            lastRev = rev
            for sink in noticeSinks.values {
                sink.yield(notice)
            }
            return .noticeDelivered
        case .slice(let rev, let slice):
            guard follows(rev), var current = state else {
                return beginResync()
            }
            lastRev = rev
            if case .unknown = slice {
                return .ignoredUnknownSlice
            }
            slice.apply(to: &current)
            state = current
            publish(current)
            return .applied
        }
    }

    private func take(_ snapshot: WireState, rev: UInt64) -> Outcome {
        state = snapshot
        lastRev = rev
        revKnown = true
        awaitingSnapshot = false
        failure = nil
        publish(snapshot)
        return .applied
    }

    private func publish(_ taken: WireState) {
        for sink in stateSinks.values {
            sink.yield(taken)
        }
    }

    private func follows(_ rev: UInt64) -> Bool {
        revKnown && rev == lastRev + 1
    }

    private func beginResync() -> Outcome {
        awaitingSnapshot = true
        return .gap
    }

    private func forgetNotices(_ id: UInt64) {
        noticeSinks[id] = nil
    }

    private func forgetStates(_ id: UInt64) {
        stateSinks[id] = nil
    }

    private func serially<Value: Sendable>(
        _ operation: @escaping @MainActor @Sendable () async -> Value
    ) async -> Value {
        let previous = lifecycle
        let step = Task { @MainActor in
            await previous?.value
            return await operation()
        }
        lifecycle = Task {
            _ = await step.value
        }
        return await step.value
    }

    private func open(epoch current: UInt64) async -> Result<AsyncStream<String>, CoreFailure> {
        do throws(CoreFailure) {
            try ensureCurrent(current)
            if !backendStarted {
                try await backend.start()
                backendStarted = true
            }
            try ensureCurrent(current)
            return .success(try await backend.subscribe())
        } catch {
            return .failure(error)
        }
    }

    private func ensureCurrent(_ current: UInt64) throws(CoreFailure) {
        guard epoch == current else {
            throw CoreFailure.code(.cancelled)
        }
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

    private func launch(_ first: AsyncStream<String>, epoch current: UInt64) {
        pump = Task { [weak self, backend] in
            var stream = first
            while true {
                var step = Step.keep
                for await raw in stream {
                    guard let store = self, store.epoch == current else {
                        return
                    }
                    step = store.ingest(raw)
                    if step != .keep {
                        break
                    }
                }
                guard self?.proceed(after: step, epoch: current) == true else {
                    return
                }
                do throws(CoreFailure) {
                    stream = try await backend.subscribe()
                } catch {
                    self?.end(epoch: current, failure: error)
                    return
                }
                guard self?.resubscribed(epoch: current) == true else {
                    return
                }
            }
        }
    }

    private func proceed(after step: Step, epoch current: UInt64) -> Bool {
        guard epoch == current else {
            return false
        }
        switch step {
        case .resubscribe:
            return true
        case .keep:
            end(epoch: current, failure: .streamEnded)
            return false
        case .halt:
            end(epoch: current, failure: nil)
            return false
        }
    }

    private func resubscribed(epoch current: UInt64) -> Bool {
        guard epoch == current else {
            return false
        }
        revKnown = false
        return true
    }

    private func end(epoch current: UInt64, failure reason: CoreFailure?) {
        guard epoch == current else {
            return
        }
        if let reason {
            failure = reason
        }
        pump = nil
    }
}
