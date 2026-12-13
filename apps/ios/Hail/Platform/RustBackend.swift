import Foundation
import HailCoreFFI
import HailModel
import os

final class RustBackend: CoreBackend, Sendable {
    static let maxRequestBytes = 64 * 1024
    static let defaultStartLimit: Duration = .seconds(20)

    private let session: CoreSession

    init(startLimit: Duration = RustBackend.defaultStartLimit) {
        session = CoreSession(startLimit: startLimit)
    }

    func start() async throws(CoreFailure) {
        try await session.start()
    }

    func execute(_ request: Request) async throws(CoreFailure) -> JSONValue {
        let text = try Self.encode(request)
        let core = try await session.running()
        let answer: String
        do {
            answer = try await core.execute(request: text)
        } catch {
            throw CoreFailure.from(error)
        }
        return try Self.decode(answer)
    }

    func subscribe() async throws(CoreFailure) -> AsyncStream<String> {
        try await session.subscribe()
    }

    func shutdown() async {
        await session.shutdown()
    }

    static func encode(_ request: Request) throws(CoreFailure) -> String {
        let text: String
        do {
            text = try request.jsonString()
        } catch {
            CoreSession.logger.error(
                "a \(request.command, privacy: .public) request could not be encoded")
            throw CoreFailure.code(.invalidArgument)
        }
        guard text.utf8.count <= maxRequestBytes else {
            CoreSession.logger.error(
                "a \(request.command, privacy: .public) request is larger than 64 KiB")
            throw CoreFailure.code(.invalidArgument)
        }
        return text
    }

    static func decode(_ answer: String) throws(CoreFailure) -> JSONValue {
        do {
            return try JSONDecoder().decode(JSONValue.self, from: Data(answer.utf8))
        } catch {
            CoreSession.logger.error("a core answer is not JSON")
            throw CoreFailure.invalidResponse
        }
    }
}

actor CoreSession {
    static let logger = Logger(subsystem: CoreLog.subsystem, category: "backend")

    private typealias Launch = Task<Result<HailCore, CoreFailure>, Never>

    private enum Phase {
        case idle
        case starting(UInt64, Launch)
        case running(HailCore)
    }

    private enum Arrival: Sendable {
        case started(Result<HailCore, CoreFailure>)
        case timedOut
        case cancelled
    }

    private let startLimit: Duration
    private var phase = Phase.idle
    private var attempt: UInt64 = 0
    private var stopping: Task<Void, Never>?
    private var relay: StateRelay?

    init(startLimit: Duration) {
        self.startLimit = startLimit
    }

    func start() async throws(CoreFailure) {
        await stopping?.value
        guard case .idle = phase else {
            Self.logger.error("the core was started again while it runs")
            throw CoreFailure.code(.refused)
        }
        attempt &+= 1
        let current = attempt
        let launch = Launch.detached { await Self.launch() }
        phase = .starting(current, launch)
        let arrival = await Self.arrival(of: launch, within: startLimit)
        guard case .starting(current, _) = phase else {
            throw CoreFailure.code(.cancelled)
        }
        switch arrival {
        case .started(.success(let core)):
            phase = .running(core)
        case .started(.failure(let failure)):
            phase = .idle
            throw failure
        case .timedOut:
            phase = .idle
            Self.abandon(launch)
            Self.logger.error("the core did not start in time")
            throw CoreFailure.code(.unavailable)
        case .cancelled:
            phase = .idle
            Self.abandon(launch)
            throw CoreFailure.code(.cancelled)
        }
    }

    func running() throws(CoreFailure) -> HailCore {
        guard case .running(let core) = phase else {
            throw CoreFailure.code(.unavailable)
        }
        return core
    }

    func subscribe() async throws(CoreFailure) -> AsyncStream<String> {
        let core = try running()
        let (stream, continuation) = AsyncStream.makeStream(
            of: String.self, bufferingPolicy: .unbounded)
        let listener = StateRelay(continuation)
        do {
            try await core.subscribe(listener: listener)
        } catch {
            listener.onClosed()
            throw CoreFailure.from(error)
        }
        guard case .running(let now) = phase, now === core else {
            listener.onClosed()
            throw CoreFailure.code(.stopping)
        }
        relay = listener
        return stream
    }

    func shutdown() async {
        switch phase {
        case .idle:
            break
        case .starting(_, let launch):
            phase = .idle
            Self.abandon(launch)
        case .running(let core):
            phase = .idle
            relay?.onClosed()
            relay = nil
            let previous = stopping
            stopping = Task {
                await previous?.value
                await Self.stop(core)
            }
        }
        await stopping?.value
    }

    private static func launch() async -> Result<HailCore, CoreFailure> {
        do {
            let settings = try CoreEnvironment.settings()
            return .success(try await startCore(settings: settings, log: CoreLog()))
        } catch let failure as CoreFailure {
            return .failure(failure)
        } catch {
            return .failure(CoreFailure.from(error))
        }
    }

    private static func stop(_ core: HailCore) async {
        do {
            try await core.shutdown()
        } catch {
            logger.error(
                "the core did not stop cleanly: \(CoreFailure.from(error).logCode, privacy: .public)"
            )
        }
    }

    private static func abandon(_ launch: Launch) {
        Task.detached {
            if case .success(let core) = await launch.value {
                await stop(core)
            }
        }
    }

    private static func arrival(of launch: Launch, within limit: Duration) async -> Arrival {
        let rendezvous = Rendezvous<Arrival>()
        Task.detached {
            rendezvous.resolve(.started(await launch.value))
        }
        let timer = Task.detached {
            do {
                try await Task.sleep(for: limit)
            } catch {
                return
            }
            rendezvous.resolve(.timedOut)
        }
        let arrival = await withTaskCancellationHandler {
            await rendezvous.wait()
        } onCancel: {
            rendezvous.resolve(.cancelled)
        }
        timer.cancel()
        return arrival
    }
}

final class StateRelay: StateListener, Sendable {
    private let continuation: AsyncStream<String>.Continuation

    init(_ continuation: AsyncStream<String>.Continuation) {
        self.continuation = continuation
    }

    func onMessage(message: String) {
        continuation.yield(message)
    }

    func onClosed() {
        continuation.finish()
    }
}

final class Rendezvous<Value: Sendable>: Sendable {
    private struct Slot: Sendable {
        var waiter: CheckedContinuation<Value, Never>?
        var value: Value?
    }

    private let slot = OSAllocatedUnfairLock(initialState: Slot())

    func wait() async -> Value {
        await withCheckedContinuation { waiter in
            let ready = slot.withLock { slot -> Value? in
                guard let value = slot.value else {
                    slot.waiter = waiter
                    return nil
                }
                return value
            }
            if let ready {
                waiter.resume(returning: ready)
            }
        }
    }

    func resolve(_ value: Value) {
        let waiter = slot.withLock { slot -> CheckedContinuation<Value, Never>? in
            guard slot.value == nil else {
                return nil
            }
            slot.value = value
            let waiter = slot.waiter
            slot.waiter = nil
            return waiter
        }
        waiter?.resume(returning: value)
    }
}

extension CoreFailure {
    static func from(_ error: any Error) -> CoreFailure {
        guard let coreError = error as? CoreError else {
            CoreSession.logger.error(
                "the core failed with \(String(describing: type(of: error)), privacy: .public)")
            return .code(.failed)
        }
        switch coreError {
        case .Code(let code):
            return .code(ErrorCode(wireValue: code))
        }
    }

    var logCode: String {
        switch self {
        case .code(let code): code.wireValue
        case .invalidResponse: "invalid_response"
        case .streamEnded: "stream_ended"
        }
    }
}
