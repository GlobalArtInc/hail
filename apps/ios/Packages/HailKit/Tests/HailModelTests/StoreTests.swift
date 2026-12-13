import Foundation
import Testing

@testable import HailModel

@MainActor
struct StoreTests {
    private func store(
        _ scripts: [[Message]] = [],
        handler: @escaping MockBackend.Handler = { _ in .success(.null) }
    ) -> (Store, MockBackend) {
        let backend = MockBackend(subscriptions: scripts, handler: handler)
        return (Store(backend: backend), backend)
    }

    private func signedIn(rev: UInt64) throws -> Message {
        try Fixtures.rebased("snapshot-signed-in.json", rev: rev)
    }

    @Test
    func aSnapshotReplacesEverything() throws {
        let (store, _) = store()
        store.apply(try Fixtures.rebased("snapshot-first-run.json", rev: 1))
        store.apply(try signedIn(rev: 5))
        #expect(store.state == (try Fixtures.state("snapshot-signed-in.json")))
        #expect(store.lastRev == 5)
    }

    @Test
    func aSliceWithTheNextRevReplacesOnlyItsPart() throws {
        let (store, _) = store()
        store.apply(try signedIn(rev: 12))
        let before = try #require(store.state)
        let outcome = store.apply(try Fixtures.rebased("slice-calls.json", rev: 13))
        #expect(outcome == .applied)
        let after = try #require(store.state)
        #expect(after.calls.count == 2)
        var expected = before
        expected.calls = after.calls
        #expect(after == expected)
        #expect(store.lastRev == 13)
    }

    @Test
    func aSliceWithARevAtOrBelowTheLastIsDropped() throws {
        let (store, _) = store()
        store.apply(try signedIn(rev: 12))
        let before = store.state
        #expect(store.apply(try Fixtures.rebased("slice-calls.json", rev: 12)) == .droppedStale)
        #expect(store.apply(try Fixtures.rebased("slice-calls.json", rev: 3)) == .droppedStale)
        #expect(store.state == before)
        #expect(store.lastRev == 12)
    }

    @Test
    func anUnknownSliceIsIgnoredButConsumesItsRev() throws {
        let (store, _) = store()
        store.apply(try signedIn(rev: 12))
        let before = store.state
        let message = try Message(
            json: #"{"type":"slice","rev":13,"slice":"future","value":{"a":1}}"#)
        #expect(store.apply(message) == .ignoredUnknownSlice)
        #expect(store.state == before)
        #expect(store.lastRev == 13)
    }

    @Test
    func aStaleSnapshotIsDropped() throws {
        let (store, _) = store()
        store.apply(try signedIn(rev: 12))
        let before = store.state
        let outcome = store.apply(try Fixtures.rebased("snapshot-first-run.json", rev: 4))
        #expect(outcome == .droppedStale)
        #expect(store.state == before)
        #expect(store.lastRev == 12)
    }

    @Test
    func aNoticeFollowsTheRevRulesAndLeavesTheStateAlone() async throws {
        let (store, _) = store()
        var iterator = store.makeNotices().makeAsyncIterator()
        store.apply(try signedIn(rev: 12))
        let before = store.state
        let notice = WireNotice(kind: .callEnded, details: ["callId": .string("4")])
        #expect(store.apply(.notice(rev: 13, notice: notice)) == .noticeDelivered)
        #expect(store.apply(.notice(rev: 13, notice: notice)) == .droppedStale)
        #expect(store.lastRev == 13)
        #expect(store.state == before)
        #expect(await iterator.next() == notice)
        #expect(store.apply(.notice(rev: 15, notice: notice)) == .gap)
        #expect(store.lastRev == 13)
    }

    @Test
    func aStateStreamGetsTheCurrentStateAndThenEveryStateTakenWithoutMerging() async throws {
        let (store, _) = store()
        store.apply(try signedIn(rev: 12))
        let signedInState = try #require(store.state)
        var states = store.makeStates().makeAsyncIterator()
        store.apply(try Fixtures.rebased("slice-calls.json", rev: 13))
        let withCalls = try #require(store.state)
        store.apply(try signedIn(rev: 14))
        #expect(await states.next() == signedInState)
        #expect(await states.next() == withCalls)
        #expect(await states.next() == signedInState)
    }

    @Test
    func aSliceBeforeAnySnapshotIsAGapAndLaterSlicesWaitForTheSnapshot() throws {
        let (store, _) = store()
        #expect(store.apply(try Fixtures.rebased("slice-calls.json", rev: 3)) == .gap)
        let waiting = store.apply(try Fixtures.rebased("slice-calls.json", rev: 4))
        #expect(waiting == .droppedAwaitingSnapshot)
        #expect(store.state == nil)
        #expect(store.apply(try signedIn(rev: 2)) == .applied)
        #expect(store.lastRev == 2)
    }

    @Test
    func aGapCausesExactlyOneResubscribe() async throws {
        let first = [
            try signedIn(rev: 10),
            try Fixtures.rebased("slice-calls.json", rev: 11),
            try Fixtures.rebased("slice-calls.json", rev: 13),
            try Fixtures.rebased("slice-calls.json", rev: 14),
        ]
        let second = [
            try Fixtures.rebased("slice-calls.json", rev: 15),
            try Fixtures.rebased("snapshot-first-run.json", rev: 2),
        ]
        let (store, backend) = store([first, second])
        try await store.start()
        await store.waitForStreamEnd()
        #expect(await backend.subscribeCount == 2)
        #expect(store.failure == .streamEnded)
        #expect(store.lastRev == 2)
        #expect(store.state == (try Fixtures.state("snapshot-first-run.json")))
    }

    @Test
    func aMessageThatDoesNotDecodeResyncsOnceThenStops() async throws {
        let backend = RawBackend(scripts: [
            [try signedIn(rev: 1).jsonString(), "not json"],
            ["not json"],
        ])
        let store = Store(backend: backend)
        try await store.start()
        await store.waitForStreamEnd()
        #expect(await backend.subscribeCount == 2)
        #expect(store.failure == .invalidResponse)
    }

    @Test
    func aTypedResultComesBackFromExecute() async throws {
        let (store, backend) = store(handler: { _ in .success(.object(["callId": .string("9")])) })
        let result = try await backend.execute(
            .callDial(accountId: "a", target: "201"), as: WireDialResult.self)
        #expect(result == WireDialResult(callId: "9"))
        _ = try await store.execute(.callHangup(callId: "9"))
        #expect(await backend.executed.last == .callHangup(callId: "9"))
    }

    @Test
    func aRefusalFromTheCoreSurfacesAsItsCode() async throws {
        let (store, _) = store(handler: { _ in .failure(.code(.refused)) })
        await #expect(throws: CoreFailure.code(.refused)) {
            try await store.execute(.signinSkip)
        }
    }
}

private actor RawBackend: CoreBackend {
    private var scripts: [[String]]
    private(set) var subscribeCount = 0

    init(scripts: [[String]]) {
        self.scripts = scripts
    }

    func start() async throws(CoreFailure) {}

    func execute(_ request: Request) async throws(CoreFailure) -> JSONValue { .null }

    func subscribe() async throws(CoreFailure) -> AsyncStream<String> {
        subscribeCount += 1
        guard !scripts.isEmpty else {
            throw CoreFailure.code(.unavailable)
        }
        let script = scripts.removeFirst()
        let (stream, continuation) = AsyncStream.makeStream(of: String.self)
        for line in script {
            continuation.yield(line)
        }
        continuation.finish()
        return stream
    }

    func shutdown() async {}
}
