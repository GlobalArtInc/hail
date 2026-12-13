import Testing

@testable import HailModel

@MainActor
struct StoreLifecycleTests {
    private func signedIn(rev: UInt64) throws -> Message {
        try Fixtures.rebased("snapshot-signed-in.json", rev: rev)
    }

    private func gated(_ gate: GatedBackend.Gate) throws -> (
        AsyncStream<Void>, AsyncStream<Void>.Continuation, GatedBackend
    ) {
        let (entered, enteredSink) = AsyncStream.makeStream(of: Void.self)
        let (release, releaseSink) = AsyncStream.makeStream(of: Void.self)
        let backend = GatedBackend(
            gate: gate, entered: enteredSink, release: release,
            snapshot: try signedIn(rev: 1).jsonString())
        return (entered, releaseSink, backend)
    }

    @Test
    func overlappingStartsSubscribeOnce() async throws {
        let backend = MockBackend(
            subscriptions: [[try signedIn(rev: 1)], [try signedIn(rev: 1)]], keepOpen: true)
        let store = Store(backend: backend)
        async let first: Void = store.start()
        async let second: Void = store.start()
        _ = try await (first, second)
        #expect(await backend.startCount == 1)
        #expect(await backend.subscribeCount == 1)
        await store.stop()
    }

    @Test
    func startAfterTheStreamEndsSubscribesWithoutStartingTheBackendAgain() async throws {
        let backend = MockBackend(subscriptions: [[try signedIn(rev: 4)], [try signedIn(rev: 1)]])
        let store = Store(backend: backend)
        try await store.start()
        await store.waitForStreamEnd()
        #expect(store.failure == .streamEnded)
        try await store.start()
        await store.waitForStreamEnd()
        #expect(await backend.startCount == 1)
        #expect(await backend.subscribeCount == 2)
        #expect(store.lastRev == 1)
    }

    @Test
    func aStopDuringStartCancelsItAndShutsDownAfterTheStart() async throws {
        let (entered, release, backend) = try gated(.start)
        let store = Store(backend: backend)
        let starting = Task { try await store.start() }
        for await _ in entered {
            break
        }
        let stopping = Task { await store.stop() }
        await Task.yield()
        release.yield()
        await stopping.value
        await #expect(throws: CoreFailure.code(.cancelled)) {
            try await starting.value
        }
        #expect(await backend.log == ["start", "start-done", "shutdown", "shutdown-done"])
        #expect(store.failure == nil)
    }

    @Test
    func aStartDuringStopWaitsForTheShutdown() async throws {
        let (entered, release, backend) = try gated(.shutdown)
        let store = Store(backend: backend)
        try await store.start()
        let stopping = Task { await store.stop() }
        for await _ in entered {
            break
        }
        let restarting = Task { try await store.start() }
        await Task.yield()
        release.yield()
        await stopping.value
        try await restarting.value
        let expected = [
            "start", "start-done", "subscribe", "shutdown", "shutdown-done",
            "start", "start-done", "subscribe",
        ]
        #expect(await backend.log == expected)
        #expect(store.failure == nil)
        await store.stop()
    }

    @Test
    func noticesKeepFlowingAfterStopAndStart() async throws {
        let backend = MockBackend(
            subscriptions: [[try signedIn(rev: 1)], [try signedIn(rev: 1)]], keepOpen: true)
        let store = Store(backend: backend)
        var notices = store.makeNotices().makeAsyncIterator()
        try await store.start()
        let first = WireNotice(kind: .callEnded)
        try await backend.emit(.notice(rev: 2, notice: first))
        #expect(await notices.next() == first)
        await store.stop()
        try await store.start()
        let second = WireNotice(kind: .callEnded, details: ["callId": .string("2")])
        try await backend.emit(.notice(rev: 2, notice: second))
        #expect(await notices.next() == second)
        await store.stop()
    }

    @Test
    func aCancelledConsumerLeavesNoticesForTheNextOne() async throws {
        let backend = MockBackend(subscriptions: [[try signedIn(rev: 1)]], keepOpen: true)
        let store = Store(backend: backend)
        let abandoned = store.makeNotices()
        let consumer = Task {
            for await _ in abandoned {}
        }
        consumer.cancel()
        await consumer.value
        var notices = store.makeNotices().makeAsyncIterator()
        try await store.start()
        let notice = WireNotice(kind: .callEnded)
        try await backend.emit(.notice(rev: 2, notice: notice))
        #expect(await notices.next() == notice)
        await store.stop()
    }

    @Test
    func aStoreWithoutOwnersGoesAwayAndEndsItsNotices() async throws {
        let backend = MockBackend(subscriptions: [[try signedIn(rev: 1)]], keepOpen: true)
        var store: Store? = Store(backend: backend)
        weak let watched = store
        var notices = try #require(store).makeNotices().makeAsyncIterator()
        try await store?.start()
        let notice = WireNotice(kind: .callEnded)
        try await backend.emit(.notice(rev: 2, notice: notice))
        #expect(await notices.next() == notice)
        store = nil
        #expect(watched == nil)
        #expect(await notices.next() == nil)
    }
}

private actor GatedBackend: CoreBackend {
    enum Gate {
        case start
        case shutdown
    }

    private(set) var log: [String] = []
    private var gate: Gate?
    private let entered: AsyncStream<Void>.Continuation
    private let release: AsyncStream<Void>
    private let snapshot: String
    private var live: AsyncStream<String>.Continuation?

    init(
        gate: Gate, entered: AsyncStream<Void>.Continuation, release: AsyncStream<Void>,
        snapshot: String
    ) {
        self.gate = gate
        self.entered = entered
        self.release = release
        self.snapshot = snapshot
    }

    func start() async throws(CoreFailure) {
        log.append("start")
        await pass(.start)
        log.append("start-done")
    }

    func execute(_ request: Request) async throws(CoreFailure) -> JSONValue { .null }

    func subscribe() async throws(CoreFailure) -> AsyncStream<String> {
        log.append("subscribe")
        let (stream, continuation) = AsyncStream.makeStream(of: String.self)
        continuation.yield(snapshot)
        live?.finish()
        live = continuation
        return stream
    }

    func shutdown() async {
        log.append("shutdown")
        await pass(.shutdown)
        live?.finish()
        live = nil
        log.append("shutdown-done")
    }

    private func pass(_ point: Gate) async {
        guard gate == point else {
            return
        }
        gate = nil
        entered.yield()
        for await _ in release {
            return
        }
    }
}
