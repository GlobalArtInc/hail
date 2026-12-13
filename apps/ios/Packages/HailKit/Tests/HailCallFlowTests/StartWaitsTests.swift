import Foundation
import HailCallFlow
import Testing

@MainActor
final class Alarm {
    private var rung = false
    private var sleepers: [CheckedContinuation<Void, Never>] = []

    func sleep() async {
        guard !rung else {
            return
        }
        await withCheckedContinuation { sleepers.append($0) }
    }

    func ring() {
        rung = true
        for sleeper in sleepers {
            sleeper.resume()
        }
        sleepers.removeAll()
    }
}

@MainActor
struct StartWaitsTests {
    let call = UUID()
    let alarm = Alarm()
    let waits: StartWaits
    let expired: Expired

    @MainActor
    final class Expired {
        var calls: [UUID] = []
    }

    init() {
        let alarm = alarm
        waits = StartWaits(limit: .seconds(20)) { _ in await alarm.sleep() }
        let expired = Expired()
        self.expired = expired
        waits.expired = { expired.calls.append($0) }
    }

    @Test func anOutcomeBeforeTheWaitIsKeptForIt() async {
        #expect(waits.begin(call))
        waits.settle(call, .placed)
        #expect(await waits.wait(call) == .placed)
        #expect(waits.isEmpty)
    }

    @Test func aWaitBeforeTheOutcomeResumesOnce() async {
        #expect(waits.begin(call))
        let waiting = Task { await waits.wait(call) }
        while !waits.isWaiting(call) {
            await Task.yield()
        }
        waits.settle(call, .failed(.tooManyCalls))
        waits.settle(call, .placed)
        #expect(await waiting.value == .failed(.tooManyCalls))
        #expect(waits.isEmpty)
    }

    @Test func aSecondDialIsRefusedWithoutTouchingTheFirst() async {
        #expect(waits.begin(call))
        #expect(!waits.begin(UUID()))
        waits.settle(call, .placed)
        #expect(await waits.wait(call) == .placed)
        #expect(waits.begin(UUID()))
    }

    @Test func aSecondSettleIsANoOp() async {
        #expect(waits.begin(call))
        waits.settle(call, .ended)
        waits.settle(call, .placed)
        #expect(await waits.wait(call) == .ended)
    }

    @Test func resetSettlesEveryStart() async {
        #expect(waits.begin(call))
        waits.settleAll(.ended)
        #expect(await waits.wait(call) == .ended)
        #expect(waits.isEmpty)
    }

    @Test func aRefusedRequestDropsTheStart() async {
        #expect(waits.begin(call))
        waits.abandon(call)
        #expect(waits.isEmpty)
        waits.settle(call, .placed)
        #expect(waits.isEmpty)
        alarm.ring()
        for _ in 0..<10 {
            await Task.yield()
        }
        #expect(expired.calls.isEmpty)
        #expect(waits.isEmpty)
    }

    @Test func theLimitDuringTheRequestFailsTheStartForTheLaterWait() async {
        #expect(waits.begin(call))
        alarm.ring()
        while expired.calls.isEmpty {
            await Task.yield()
        }
        #expect(expired.calls == [call])
        #expect(!waits.isEmpty)
        #expect(await waits.wait(call) == StartWaits.timedOut)
        #expect(waits.isEmpty)
        #expect(expired.calls == [call])
    }

    @Test func theLimitFailsTheStartAndEndsTheCallOnce() async {
        #expect(waits.begin(call))
        alarm.ring()
        #expect(await waits.wait(call) == StartWaits.timedOut)
        #expect(expired.calls == [call])
        #expect(waits.isEmpty)
    }

    @Test func anOutcomeAfterTheLimitChangesNothing() async {
        #expect(waits.begin(call))
        let waiting = Task { await waits.wait(call) }
        while !waits.isWaiting(call) {
            await Task.yield()
        }
        alarm.ring()
        #expect(await waiting.value == StartWaits.timedOut)
        waits.settle(call, .placed)
        #expect(waits.isEmpty)
        #expect(expired.calls == [call])
    }

    @Test func aSettledStartNeverExpires() async {
        #expect(waits.begin(call))
        waits.settle(call, .placed)
        alarm.ring()
        for _ in 0..<10 {
            await Task.yield()
        }
        #expect(await waits.wait(call) == .placed)
        #expect(expired.calls.isEmpty)
    }
}
