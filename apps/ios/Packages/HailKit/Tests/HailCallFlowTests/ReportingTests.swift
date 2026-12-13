import Foundation
import HailCallFlow
import HailModel
import Testing

@MainActor
struct ReportingTests {
    let recorder = Recorder()
    let coordinator: CallCoordinator

    init() {
        coordinator = CallCoordinator(sink: recorder, reporter: recorder)
    }

    private func establishedOutgoing() throws -> UUID {
        try establishOutgoing(coordinator, recorder)
    }

    @Test func namesCarryTheAccountOnlyWithTwoAccounts() {
        let named = wireCall(
            "c1", .incoming, .incoming, displayName: "Priya Nair", peer: "sip:+3612345@lab")
        let bare = wireCall("c2", .incoming, .incoming, peer: "sips:alice@lab;transport=tls")
        let two = ["a1": "Office", "a2": "Home"]
        #expect(
            CallIdentity(call: named, snapshot: snapshot([]))
                == CallIdentity(name: "Priya Nair", handle: "+3612345", handleKind: .phoneNumber))
        #expect(
            CallIdentity(call: named, snapshot: snapshot([], labels: two)).name
                == "Priya Nair · Office")
        #expect(
            CallIdentity(call: bare, snapshot: snapshot([]))
                == CallIdentity(name: "alice", handle: "alice", handleKind: .generic))
    }

    @Test func anEscapedHashIsReportedAsAHash() {
        let call = wireCall("c1", .incoming, .incoming, peer: "sip:*72%23@lab:5062")
        let identity = CallIdentity(call: call, snapshot: snapshot([]))
        #expect(identity.handle == "*72#")
        #expect(identity.name == "*72#")
        #expect(identity.handleKind == .phoneNumber)
    }

    @Test func devModePrefixesTheReportedName() {
        let call = wireCall("c1", .incoming, .incoming, displayName: "Priya Nair")
        coordinator.stateChanged(
            snapshot([call], labels: ["a1": "Office", "a2": "Home"], dev: true))
        guard case .incoming(_, let identity) = recorder.events.first else {
            Issue.record("no incoming report")
            return
        }
        #expect(identity.name == "DEV · Priya Nair · Office")
    }

    @Test func doNotDisturbCallsAreNeverReported() {
        let ringing = [wireCall("c1", .incoming, .incoming)]
        coordinator.stateChanged(snapshot(ringing, dnd: true))
        coordinator.stateChanged(snapshot(ringing))
        #expect(recorder.events.isEmpty)
        coordinator.stateChanged(snapshot(ringing + [wireCall("c2", .incoming, .incoming)]))
        #expect(recorder.events.count == 1)
        #expect(coordinator.call(forCallId: "c2") != nil)
    }

    @Test func consultationCallIsStartedInCallKitWithoutADial() throws {
        let original = try establishedOutgoing()
        recorder.clear()
        coordinator.stateChanged(
            snapshot([
                wireCall("c1", .outgoing, .established, media: .held),
                wireCall("c2", .outgoing, .calling, consultFor: "c1"),
            ]))
        guard case .requestOutgoing(let consult, _) = recorder.events.last else {
            throw MissingEvent()
        }
        #expect(recorder.events.first == .held(original, true))
        let start = CallAction(call: consult, kind: .start(accountId: "a1", target: "300"))
        coordinator.perform(start)
        coordinator.stateChanged(
            snapshot([
                wireCall("c1", .outgoing, .established, media: .held),
                wireCall("c2", .outgoing, .established, consultFor: "c1"),
            ]))
        #expect(recorder.commands.isEmpty)
        #expect(recorder.events.contains(.fulfilled(start.id)))
        #expect(recorder.events.last == .connected(consult))
    }

    @Test func callOfAnAcceptedTransferRequestIsStartedInCallKitWithoutADial() throws {
        _ = try establishedOutgoing()
        coordinator.stateChanged(snapshot([askedToTransfer()]))
        recorder.clear()
        coordinator.stateChanged(
            snapshot([
                wireCall("c1", .outgoing, .established, media: .held),
                wireCall("c2", .outgoing, .calling, peer: "sip:300@lab"),
            ]))
        guard case .requestOutgoing(let transferred, let identity) = recorder.events.last else {
            throw MissingEvent()
        }
        #expect(identity.handle == "300")
        let start = CallAction(call: transferred, kind: .start(accountId: "", target: "300"))
        coordinator.perform(start)
        #expect(recorder.commands.isEmpty)
        #expect(recorder.events.contains(.fulfilled(start.id)))
        #expect(coordinator.call(forCallId: "c2") == transferred)
    }

    @Test func otherOutgoingCallsAreNotTakenForTransferredCalls() throws {
        _ = try establishedOutgoing()
        coordinator.stateChanged(snapshot([askedToTransfer()]))
        coordinator.stateChanged(snapshot([wireCall("c1", .outgoing, .established)]))
        coordinator.perform(CallAction(call: UUID(), kind: .start(accountId: "a1", target: "201")))
        let dialling = snapshot([
            wireCall("c1", .outgoing, .established), wireCall("c2", .outgoing, .calling),
        ])
        coordinator.stateChanged(dialling)
        let id = try #require(recorder.id(of: dial("201")))
        coordinator.commandCompleted(id, outcome: .failed(.code(.refused)))
        coordinator.stateChanged(dialling)
        #expect(!recorder.events.contains { if case .requestOutgoing = $0 { true } else { false } })
        #expect(coordinator.callCount == 1)
    }

    private func askedToTransfer() -> WireCall {
        var call = wireCall("c1", .outgoing, .established)
        call.transferRequest = WireTransferRequest(id: "t1", target: "sip:300@lab")
        return call
    }

    @Test func startForAConsultationThatAlreadyEndedDialsNothing() throws {
        _ = try establishedOutgoing()
        coordinator.stateChanged(
            snapshot([
                wireCall("c1", .outgoing, .established, media: .held),
                wireCall("c2", .outgoing, .calling, consultFor: "c1"),
            ]))
        guard case .requestOutgoing(let consult, _) = recorder.events.last else {
            throw MissingEvent()
        }
        coordinator.stateChanged(snapshot([wireCall("c1", .outgoing, .established, media: .held)]))
        coordinator.stateChanged(snapshot([wireCall("c1", .outgoing, .established)]))
        recorder.clear()
        let start = CallAction(call: consult, kind: .start(accountId: "a1", target: "300"))
        coordinator.perform(start)
        #expect(recorder.events == [.failed(start.id)])
        #expect(coordinator.lastFailure == .unknownCall(consult))
    }

    @Test func atMostTwoCallsReachCallKit() throws {
        #expect(CallKitConfiguration.hail.maximumCallGroups == 2)
        _ = try establishedOutgoing()
        let calls = [
            wireCall("c1", .outgoing, .established), wireCall("c2", .incoming, .incoming),
            wireCall("c3", .incoming, .incoming),
        ]
        coordinator.stateChanged(snapshot(calls))
        let third = CallAction(call: UUID(), kind: .start(accountId: "a1", target: "201"))
        coordinator.perform(third)
        #expect(recorder.events.last == .failed(third.id))
        #expect(coordinator.takeStartOutcomes()[third.call] == .failed(.tooManyCalls))
        #expect(coordinator.call(forCallId: "c3") == nil)
        coordinator.stateChanged(snapshot(Array(calls.dropFirst())))
        #expect(coordinator.call(forCallId: "c3") != nil)
    }

    @Test func holdFollowsTheCoreWithoutEchoingCallKitActions() throws {
        let call = try establishedOutgoing()
        recorder.clear()
        coordinator.stateChanged(snapshot([wireCall("c1", .outgoing, .established, media: .held)]))
        #expect(recorder.events == [.held(call, true)])
        let hold = CallAction(call: call, kind: .hold(true))
        coordinator.perform(hold)
        #expect(recorder.events.last == .fulfilled(hold.id))
        let resume = CallAction(call: call, kind: .hold(false))
        coordinator.perform(resume)
        let id = try #require(recorder.id(of: .request(.callResume(callId: "c1"))))
        coordinator.stateChanged(
            snapshot([wireCall("c1", .outgoing, .established, media: .resumePending)]))
        coordinator.commandCompleted(id, outcome: .succeeded(.null))
        coordinator.stateChanged(snapshot([wireCall("c1", .outgoing, .established)]))
        #expect(
            recorder.events == [
                .held(call, true), .fulfilled(hold.id),
                .command(.request(.callResume(callId: "c1"))), .fulfilled(resume.id),
            ])
    }

    @Test func muteAndDtmfFollowTheCoreAnswer() throws {
        let call = try establishedOutgoing()
        recorder.clear()
        let mute = CallAction(call: call, kind: .mute(true))
        let digits = CallAction(call: call, kind: .dtmf("1x"))
        coordinator.perform(mute)
        coordinator.perform(digits)
        let muteID = try #require(
            recorder.id(of: .request(.callSetMute(callId: "c1", muted: true))))
        let dtmfID = try #require(recorder.id(of: .request(.callDtmf(callId: "c1", digits: "1x"))))
        coordinator.commandCompleted(muteID, outcome: .succeeded(.null))
        coordinator.commandCompleted(dtmfID, outcome: .failed(.code(.invalidArgument)))
        #expect(recorder.events.suffix(2) == [.fulfilled(mute.id), .failed(digits.id)])
    }

    @Test func snapshotReadsTheWireState() throws {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<7 {
            url.deleteLastPathComponent()
        }
        let file = url.appending(
            path: "crates/hail-client/tests/fixtures/wire/snapshot-signed-in.json")
        guard
            case .snapshot(_, var state) = try JSONDecoder().decode(
                Message.self, from: Data(contentsOf: file))
        else {
            throw MissingEvent()
        }
        state.doNotDisturb = true
        state.session.server = WireServer(domain: "lab", name: "Lab", devMode: true)
        let read = CallSnapshot(state)
        #expect(read.devMode && read.doNotDisturb)
        #expect(read.calls == state.calls)
        #expect(read.accountLabels.count == state.accounts.count)
    }
}
