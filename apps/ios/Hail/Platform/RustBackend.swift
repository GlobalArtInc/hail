import Foundation
import HailCoreFFI
import HailModel
import os

enum BrowserFinish: Sendable {
    typealias Handler = @Sendable (BrowserFinish) async -> Void

    case callback(String)
    case cancelled
    case failed
}

protocol SignInBrowser: BrowserLauncher, Sendable {
    func connect(_ handler: @escaping BrowserFinish.Handler)
}

final class RustBackend: CoreBackend, Sendable {
    static let maxRequestBytes = 64 * 1024
    static let defaultStartLimit: Duration = .seconds(20)

    private let session: CoreSession

    init(
        startLimit: Duration = RustBackend.defaultStartLimit,
        browser: (any SignInBrowser)? = nil,
        log: CoreLog = CoreLog()
    ) {
        let session = CoreSession(startLimit: startLimit) {
            await CoreSession.launchCore(browser: browser, log: log)
        }
        self.session = session
        browser?.connect { [weak session] finish in
            await session?.browserFinished(finish)
        }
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

    func exportDiagnostics(into directory: URL) async throws(CoreFailure) -> String {
        let core = try await session.running()
        do {
            return try await core.exportDiagnostics(
                directory: directory.path(percentEncoded: false))
        } catch {
            throw CoreFailure.from(error)
        }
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
    typealias Launcher = @Sendable () async -> Result<any HailCoreProtocol, CoreFailure>

    static let logger = Logger(subsystem: CoreLog.subsystem, category: "backend")

    private typealias Launch = Task<Result<any HailCoreProtocol, CoreFailure>, Never>

    private enum Phase {
        case idle
        case starting(UInt64, Launch)
        case running(any HailCoreProtocol)
    }

    private enum Outcome<Value: Sendable>: Sendable {
        case finished(Value)
        case timedOut
        case cancelled
    }

    private let startLimit: Duration
    private let launcher: Launcher
    private var phase = Phase.idle
    private var attempt: UInt64 = 0
    private var stopping: Task<Void, Never>?
    private var relay: StateRelay?

    init(startLimit: Duration, launcher: @escaping Launcher) {
        self.startLimit = startLimit
        self.launcher = launcher
    }

    func start() async throws(CoreFailure) {
        switch await settle() {
        case .finished:
            break
        case .timedOut:
            Self.logger.error("the previous core has not stopped yet")
            throw CoreFailure.code(.unavailable)
        case .cancelled:
            throw CoreFailure.code(.cancelled)
        }
        guard case .idle = phase else {
            Self.logger.error("the core was started again while it runs")
            throw CoreFailure.code(.refused)
        }
        attempt &+= 1
        let current = attempt
        let launch = Launch.detached { [launcher] in await launcher() }
        phase = .starting(current, launch)
        let arrival = await Self.race(launch, within: startLimit)
        guard case .starting(current, _) = phase else {
            throw CoreFailure.code(.cancelled)
        }
        switch arrival {
        case .finished(.success(let core)):
            phase = .running(core)
        case .finished(.failure(let failure)):
            phase = .idle
            throw failure
        case .timedOut:
            phase = .idle
            abandon(launch)
            Self.logger.error("the core did not start in time")
            throw CoreFailure.code(.unavailable)
        case .cancelled:
            phase = .idle
            abandon(launch)
            throw CoreFailure.code(.cancelled)
        }
    }

    func running() throws(CoreFailure) -> any HailCoreProtocol {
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
            abandon(launch)
        case .running(let core):
            phase = .idle
            relay?.onClosed()
            relay = nil
            enqueue { await Self.stop(core) }
        }
        switch await settle() {
        case .finished:
            break
        case .timedOut:
            Self.logger.error("the core did not stop in time; the next start waits for it")
        case .cancelled:
            Self.logger.error("waiting for the core to stop was cancelled")
        }
    }

    func browserFinished(_ finish: BrowserFinish) async {
        let core: any HailCoreProtocol
        do {
            core = try running()
        } catch {
            Self.logger.error("the sign-in sheet finished while the core was not running")
            return
        }
        do {
            switch finish {
            case .callback(let url):
                try await core.browserCallback(url: url)
            case .cancelled:
                _ = try await core.execute(request: RustBackend.encode(.signinCancel))
            case .failed:
                try await core.browserFailed()
            }
        } catch {
            Self.logger.error(
                "the core did not take the sign-in sheet result: \(CoreFailure.from(error).logCode, privacy: .public)"
            )
        }
    }

    static func launchCore(browser: (any BrowserLauncher)?, log: CoreLog) async -> Result<
        any HailCoreProtocol, CoreFailure
    > {
        do {
            let settings = try CoreEnvironment.settings()
            return .success(
                try await startCore(settings: settings, log: log, browser: browser))
        } catch let failure as CoreFailure {
            return .failure(failure)
        } catch {
            return .failure(CoreFailure.from(error))
        }
    }

    private static func stop(_ core: any HailCoreProtocol) async {
        do {
            try await core.shutdown()
        } catch {
            logger.error(
                "the core did not stop cleanly: \(CoreFailure.from(error).logCode, privacy: .public)"
            )
        }
    }

    private func abandon(_ launch: Launch) {
        enqueue {
            if case .success(let core) = await launch.value {
                await Self.stop(core)
            }
        }
    }

    private func enqueue(_ work: @escaping @Sendable () async -> Void) {
        let previous = stopping
        stopping = Task.detached {
            await previous?.value
            await work()
        }
    }

    private func settle() async -> Outcome<Void> {
        let deadline = ContinuousClock.now.advanced(by: startLimit)
        while let pending = stopping {
            let left = ContinuousClock.now.duration(to: deadline)
            guard left > .zero else {
                return .timedOut
            }
            let outcome = await Self.race(pending, within: left)
            guard case .finished = outcome else {
                return outcome
            }
            if stopping == pending {
                stopping = nil
            }
        }
        return .finished(())
    }

    private static func race<Value: Sendable>(
        _ work: Task<Value, Never>, within limit: Duration
    ) async -> Outcome<Value> {
        let rendezvous = Rendezvous<Outcome<Value>>()
        Task.detached {
            rendezvous.resolve(.finished(await work.value))
        }
        let timer = Task.detached {
            do {
                try await Task.sleep(for: limit)
            } catch {
                return
            }
            rendezvous.resolve(.timedOut)
        }
        let outcome = await withTaskCancellationHandler {
            await rendezvous.wait()
        } onCancel: {
            rendezvous.resolve(.cancelled)
        }
        timer.cancel()
        return outcome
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

extension RustBackend: AvatarSource {
    func avatarData(userId: String, token: String) async throws(CoreFailure) -> Data? {
        let core = try await session.running()
        do {
            return try await core.avatar(userId: userId, token: token)
        } catch {
            throw CoreFailure.from(error)
        }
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
