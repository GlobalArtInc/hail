import Foundation
import HailCoreFFI
import HailModel
import Testing
import os

final class FakeCore: HailCoreProtocol {
    private let stops: OSAllocatedUnfairLock<Int>

    init(stops: OSAllocatedUnfairLock<Int>) {
        self.stops = stops
    }

    func execute(request: String) async throws -> String {
        "{}"
    }

    func shutdown() async throws {
        stops.withLock { $0 += 1 }
    }

    func subscribe(listener: StateListener) async throws {}

    func browserCallback(url: String) async throws {}

    func browserFailed() async throws {}

    func exportDiagnostics(directory: String) async throws -> String {
        throw CoreError.Code(code: "unavailable")
    }

    func avatar(userId: String, token: String) async throws -> Data? { nil }
}

final class FakeLauncher: Sendable {
    let stops = OSAllocatedUnfairLock(initialState: 0)
    let launches = OSAllocatedUnfairLock(initialState: 0)
    let entered: AsyncStream<Void>
    private let enteredSink: AsyncStream<Void>.Continuation
    private let release: AsyncStream<Void>
    private let releaseSink: AsyncStream<Void>.Continuation
    private let holdsFirst: Bool

    init(holdsFirst: Bool) {
        self.holdsFirst = holdsFirst
        (entered, enteredSink) = AsyncStream.makeStream(of: Void.self)
        (release, releaseSink) = AsyncStream.makeStream(of: Void.self)
    }

    func session(limit: Duration = .seconds(1)) -> CoreSession {
        CoreSession(startLimit: limit) { await self.launch() }
    }

    func open() {
        releaseSink.yield()
    }

    private func launch() async -> Result<any HailCoreProtocol, CoreFailure> {
        let number = launches.withLock { count in
            count += 1
            return count
        }
        if holdsFirst, number == 1 {
            enteredSink.yield()
            for await _ in release {
                break
            }
        }
        return .success(FakeCore(stops: stops))
    }
}

struct CoreSessionTests {
    @Test
    func aSecondStartWhileTheCoreRunsIsRefused() async throws {
        let fake = FakeLauncher(holdsFirst: false)
        let session = fake.session()
        try await session.start()
        await #expect(throws: CoreFailure.code(.refused)) {
            try await session.start()
        }
        await session.shutdown()
    }

    @Test
    func shutdownIsIdempotentAndStopsTheCoreOnce() async throws {
        let fake = FakeLauncher(holdsFirst: false)
        let session = fake.session()
        try await session.start()
        await session.shutdown()
        await session.shutdown()
        #expect(fake.stops.withLock { $0 } == 1)
    }

    @Test
    func aStartAfterShutdownStartsANewCore() async throws {
        let fake = FakeLauncher(holdsFirst: false)
        let session = fake.session()
        try await session.start()
        await session.shutdown()
        try await session.start()
        #expect(fake.launches.withLock { $0 } == 2)
        await session.shutdown()
    }

    @Test(arguments: [false, true])
    func shutdownWaitsForTheCoreOfAnAbandonedStart(cancels: Bool) async throws {
        let fake = FakeLauncher(holdsFirst: true)
        let session = fake.session()
        let starting = Task { try await session.start() }
        if cancels {
            for await _ in fake.entered {
                break
            }
            starting.cancel()
        }
        let expected = CoreFailure.code(cancels ? .cancelled : .unavailable)
        await #expect(throws: expected) {
            try await starting.value
        }
        async let stopped: Void = session.shutdown()
        try await Task.sleep(for: .milliseconds(100))
        fake.open()
        await stopped
        #expect(fake.stops.withLock { $0 } == 1)
        try await session.start()
        await session.shutdown()
    }

    @Test
    func aStartWhileTheLateCoreHasNotArrivedIsUnavailable() async throws {
        let fake = FakeLauncher(holdsFirst: true)
        let session = fake.session(limit: .milliseconds(300))
        await #expect(throws: CoreFailure.code(.unavailable)) {
            try await session.start()
        }
        await #expect(throws: CoreFailure.code(.unavailable)) {
            try await session.start()
        }
        #expect(fake.launches.withLock { $0 } == 1)
        fake.open()
        await session.shutdown()
        #expect(fake.stops.withLock { $0 } == 1)
    }
}
