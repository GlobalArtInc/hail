import HailModel
import Testing

private func call(
    _ id: String, line: Int = 1, direction: WireCallDirection = .outgoing,
    phase: WireCallPhase = .established, media: WireCallMedia = .live, answered: UInt64? = 1_000,
    transfer: WireTransfer = WireTransfer(kind: .noTransfer, stage: nil, consultId: nil),
    consultFor: String? = nil
) -> WireCall {
    WireCall(
        id: id, line: line, accountId: "a1", direction: direction, peer: "sip:3012@pbx.example.com",
        displayName: "Marcus Chen", phase: phase, media: media, remoteHold: false, muted: false,
        ending: false, startedAtMs: 0, answeredAtMs: answered, transfer: transfer,
        consultFor: consultFor, transferRequest: nil)
}

private func failure(seq: UInt64, status: Int? = 486, reason: WireCallFailureReason = .busy)
    -> WireCallFailure
{
    WireCallFailure(seq: seq, peer: "3012", accountId: "a1", reason: reason, status: status)
}

struct CallFormatTests {
    @Test func timersPadMinutesAndShowHoursOnlyWhenNeeded() {
        #expect(CallClock.timer(252) == "04:12")
        #expect(CallClock.duration(252) == "4:12")
        #expect(CallClock.timer(3723) == "1:02:03")
        #expect(CallClock.seconds(from: 5_000, to: 1_000) == 0)
    }

    @Test func partyShowsTheNumberOfASipAddressAndInitialsOfTheName() {
        let party = CallParty(name: " Marcus  Chen ", peer: "sips:3012@pbx.example.com")
        #expect(party.number == "3012")
        #expect(party.isExtension)
        #expect(party.initials == "MC")
        let unknown = CallParty(name: nil, peer: "+44 20 7946 0958")
        #expect(unknown.title == "+44 20 7946 0958")
        #expect(!unknown.isExtension)
        #expect(unknown.initials == "#")
    }

    @Test func partyShowsAnEscapedHashAsAHash() {
        #expect(CallParty.displayNumber("sip:*72%23@pbx.example.com") == "*72#")
        #expect(CallParty.displayNumber("sip:*72%23@pbx.example.com:5062") == "*72#")
        #expect(CallParty.displayNumber("sips:3012@pbx.example.com") == "3012")
        #expect(CallParty(name: nil, peer: "sip:*72%23@pbx.example.com").title == "*72#")
    }

    @Test func failureStatusWinsOverReason() {
        #expect(CallFailureText(failure(seq: 1)).key == "ios.calls.failure.busy")
        #expect(
            CallFailureText(failure(seq: 1, status: 503, reason: .failed)).key
                == "ios.calls.failure.server")
        let refused = CallFailureText(failure(seq: 1, status: 418, reason: .failed))
        #expect(refused.key == "ios.calls.failure.refused" && refused.status == 418)
        #expect(
            CallFailureText(failure(seq: 1, status: nil, reason: .noAnswer)).key
                == "ios.calls.failure.no_answer")
    }

    @Test func qualityAndEncryptionFollowTheDesktopRules() {
        #expect(CallQuality(score: 4.0) == .good)
        #expect(CallQuality(score: 3.6) == .fair)
        #expect(CallQuality(score: 3.59) == .poor)
        #expect(CallQuality(score: nil) == nil)
        #expect(
            CallEncryption(stats: WireCallStats(mediaEncryption: .unencrypted), account: nil)
                == .notEncrypted)
        #expect(
            CallEncryption(stats: WireCallStats(mediaEncryption: .dtlsSrtp), account: nil)
                == .encrypted)
        #expect(CallEncryption(stats: nil, account: nil) == .unknown)
    }
}

struct CallModelTests {
    @Test func statusReadsTheWireTimestampsAndTheObservedHoldStart() {
        let talking = CallStatus(call: call("c1"), heldSince: nil, nowMs: 253_000)
        #expect(talking == .talking(seconds: 252))
        let held = CallStatus(call: call("c1", media: .held), heldSince: 200_000, nowMs: 242_000)
        #expect(held == .onHold(seconds: 42))
        #expect(
            CallStatus(call: call("c1", phase: .ringing, answered: nil), heldSince: nil, nowMs: 0)
                == .ringing)
    }

    @Test func controlsWaitForTheAnswerAndLimitTwoCalls() {
        let ringing = CallControlAvailability(
            call: call("c1", phase: .ringing, answered: nil), twoCalls: false)
        #expect(!ringing.canHold && !ringing.canAdd && !ringing.canTransfer)
        #expect(ringing.block == .notAnswered)
        let two = CallControlAvailability(call: call("c1"), twoCalls: true)
        #expect(two.canHold && !two.canAdd && two.canTransfer)
        #expect(two.block == .twoCallsOnly)
    }

    @Test func linesPickTheModeAndTheWaitingCall() {
        let lines = CallLines([
            call("c2", line: 2), call("c1", media: .held),
            call("c3", line: 3, direction: .incoming, phase: .incoming, answered: nil),
        ])
        guard case .two(let active, let held) = lines.mode else {
            Issue.record("expected two calls")
            return
        }
        #expect(active.id == "c2" && held.id == "c1")
        #expect(lines.waiting?.id == "c3" && lines.ringing == nil)
        let alone = CallLines([call("c3", direction: .incoming, phase: .incoming, answered: nil)])
        #expect(alone.ringing?.id == "c3" && alone.mode == .none)
    }

    @Test func aConsultationLegPairsWithItsOriginalCall() {
        let consulting = WireTransfer(kind: .consulting, stage: nil, consultId: "c2")
        let lines = CallLines([
            call("c1", media: .held, transfer: consulting), call("c2", line: 2, consultFor: "c1"),
        ])
        guard case .consult(let original, let leg) = lines.mode else {
            Issue.record("expected a consultation")
            return
        }
        #expect(original.id == "c1" && leg.id == "c2")
    }
}

struct CallTrackerTests {
    @Test func anAnsweredCallThatDisappearsEndsWithItsDuration() {
        var tracker = CallTracker()
        tracker.observe(calls: [call("c1")], failure: nil, nowMs: 100_000)
        tracker.observe(calls: [], failure: nil, nowMs: 253_000)
        #expect(tracker.ended?.seconds == 252)
        #expect(tracker.ended?.transferred == false)
    }

    @Test func aSucceededTransferEndsAsTransferred() {
        var tracker = CallTracker()
        let transfer = WireTransfer(kind: .blind, stage: .succeeded, consultId: nil)
        tracker.observe(calls: [call("c1", transfer: transfer)], failure: nil, nowMs: 5_000)
        tracker.observe(calls: [], failure: nil, nowMs: 6_000)
        #expect(tracker.ended?.transferred == true)
    }

    @Test func anUnansweredCallLeavesNoOutcome() {
        var tracker = CallTracker()
        tracker.observe(calls: [call("c1", phase: .ringing, answered: nil)], failure: nil, nowMs: 1)
        tracker.observe(calls: [], failure: nil, nowMs: 2)
        #expect(tracker.ended == nil && tracker.failed == nil)
    }

    @Test func aDroppedDialWaitsForItsFailureUnlessWeHungUp() {
        var tracker = CallTracker()
        tracker.observe(calls: [call("c1", phase: .calling, answered: nil)], failure: nil, nowMs: 1)
        tracker.observe(calls: [], failure: nil, nowMs: 2)
        #expect(tracker.awaitingFailure)
        tracker.observe(calls: [], failure: failure(seq: 1), nowMs: 3)
        #expect(!tracker.awaitingFailure && tracker.failed != nil)
        var hungUp = CallTracker()
        hungUp.observe(calls: [call("c2", phase: .calling, answered: nil)], failure: nil, nowMs: 1)
        hungUp.noteHangUp("c2")
        hungUp.observe(calls: [], failure: nil, nowMs: 2)
        #expect(!hungUp.awaitingFailure)
    }

    @Test func aRingingDialEndedByThePersonLeavesNoWaitAndARejectedOneStillWaits() {
        var ended = CallTracker()
        ended.observe(calls: [call("c1", phase: .ringing, answered: nil)], failure: nil, nowMs: 1)
        ended.noteHangUp("c1")
        ended.observe(calls: [], failure: nil, nowMs: 2)
        #expect(!ended.awaitingFailure && ended.failed == nil && ended.ended == nil)
        var rejected = CallTracker()
        rejected.observe(
            calls: [call("c2", phase: .ringing, answered: nil)], failure: nil, nowMs: 1)
        rejected.noteHangUp("c3")
        rejected.observe(calls: [], failure: nil, nowMs: 2)
        #expect(rejected.awaitingFailure)
        rejected.observe(calls: [], failure: failure(seq: 1), nowMs: 3)
        #expect(!rejected.awaitingFailure && rejected.failed != nil)
    }

    @Test func aNewFailureShowsOnceAndANewCallClearsIt() {
        var tracker = CallTracker()
        tracker.observe(calls: [], failure: failure(seq: 4), nowMs: 1)
        #expect(tracker.failed == nil)
        tracker.observe(calls: [], failure: failure(seq: 5), nowMs: 2)
        #expect(tracker.failed?.status == 486)
        tracker.observe(
            calls: [call("c9", phase: .calling, answered: nil)], failure: failure(seq: 5), nowMs: 3)
        #expect(tracker.failed == nil)
    }

    @Test func holdIsMeasuredFromTheFirstObservation() {
        var tracker = CallTracker()
        tracker.observe(calls: [call("c1", media: .held)], failure: nil, nowMs: 7_000)
        tracker.observe(calls: [call("c1", media: .held)], failure: nil, nowMs: 9_000)
        #expect(tracker.heldSince["c1"] == 7_000)
        tracker.observe(calls: [call("c1")], failure: nil, nowMs: 10_000)
        #expect(tracker.heldSince["c1"] == nil)
    }
}
