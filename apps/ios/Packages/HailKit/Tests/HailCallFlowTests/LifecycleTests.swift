import Foundation
import HailCallFlow
import HailModel
import Testing

@MainActor
struct LifecycleTests {
    let recorder = Recorder()
    let coordinator: CallCoordinator

    init() {
        coordinator = CallCoordinator(sink: recorder, reporter: recorder)
    }

    private func establishedOutgoing() throws -> UUID {
        try establishOutgoing(coordinator, recorder)
    }

    @Test func remoteEndReportsRemoteEndedAndFailsNothingTwice() throws {
        let call = try establishedOutgoing()
        let hold = CallAction(call: call, kind: .hold(true))
        coordinator.perform(hold)
        let holdID = try #require(recorder.id(of: .request(.callHold(callId: "c1"))))
        recorder.clear()
        coordinator.stateChanged(snapshot([]))
        coordinator.commandCompleted(holdID, outcome: .failed(.code(.notFound)))
        let end = CallAction(call: call, kind: .end)
        coordinator.perform(end)
        #expect(recorder.events == [.failed(hold.id), .ended(call, .remoteEnded), .failed(end.id)])
        #expect(coordinator.callCount == 0)
    }

    @Test func unansweredIncomingCallEndsAsUnanswered() throws {
        coordinator.stateChanged(snapshot([wireCall("c1", .incoming, .incoming)]))
        guard case .incoming(let call, _) = recorder.events.first else {
            throw MissingEvent()
        }
        coordinator.stateChanged(snapshot([]))
        #expect(recorder.events.last == .ended(call, .unanswered))
    }

    @Test func refusedDialWithAnActiveSessionFailsTheActionAndEndsTheCall() throws {
        coordinator.audioSessionActivated()
        let start = CallAction(call: UUID(), kind: .start(accountId: "a1", target: "200"))
        coordinator.perform(start)
        let id = try #require(recorder.id(of: dial()))
        coordinator.commandCompleted(id, outcome: .failed(.code(.refused)))
        #expect(
            recorder.events == [
                .startedConnecting(start.call), .command(dial()), .failed(start.id),
                .ended(start.call, .failed),
            ])
        #expect(coordinator.callCount == 0)
        #expect(
            coordinator.lastFailure
                == .commandFailed(command: "call_dial", failure: .code(.refused)))
    }

    @Test func refusedDialAfterActivationEndsTheFulfilledCall() throws {
        let start = CallAction(call: UUID(), kind: .start(accountId: "a1", target: "200"))
        coordinator.perform(start)
        coordinator.audioSessionActivated()
        let id = try #require(recorder.id(of: dial()))
        coordinator.commandCompleted(id, outcome: .failed(.streamEnded))
        #expect(recorder.events.last == .ended(start.call, .failed))
        #expect(!recorder.events.contains(.failed(start.id)))
        #expect(coordinator.callId(for: start.call) == nil)
        #expect(coordinator.callCount == 0)
        #expect(
            coordinator.takeStartOutcomes()
                == [
                    start.call: .failed(.commandFailed(command: "call_dial", failure: .streamEnded))
                ])
    }

    @Test func aStartSettlesOnceWhenTheCoreNamesTheCallOrItEnds() throws {
        let placed = CallAction(call: UUID(), kind: .start(accountId: "a1", target: "200"))
        let ended = CallAction(call: UUID(), kind: .start(accountId: "a1", target: "201"))
        coordinator.perform(placed)
        coordinator.perform(ended)
        #expect(coordinator.takeStartOutcomes().isEmpty)
        coordinator.perform(CallAction(call: ended.call, kind: .end))
        coordinator.audioSessionActivated()
        #expect(coordinator.takeStartOutcomes() == [ended.call: .ended])
        let id = try #require(recorder.id(of: dial()))
        coordinator.commandCompleted(id, outcome: .succeeded(dialled))
        #expect(coordinator.takeStartOutcomes() == [placed.call: .placed])
        coordinator.stateChanged(snapshot([]))
        coordinator.stateChanged(snapshot([wireCall("c1", .outgoing, .calling)]))
        coordinator.stateChanged(snapshot([]))
        #expect(coordinator.takeStartOutcomes().isEmpty)
    }

    @Test func actionsOnUnknownCallsFail() {
        let call = UUID()
        let kinds: [CallAction.Kind] = [.answer, .end, .hold(true), .mute(true), .dtmf("1")]
        let actions = kinds.map { CallAction(call: call, kind: $0) }
        for action in actions {
            coordinator.perform(action)
        }
        #expect(recorder.events == actions.map { .failed($0.id) })
        #expect(coordinator.lastFailure == .unknownCall(call))
    }

    @Test func endingALiveCallHangsUpOnceAndReleasesThePair() throws {
        let call = try establishedOutgoing()
        recorder.clear()
        let end = CallAction(call: call, kind: .end)
        coordinator.perform(end)
        coordinator.stateChanged(snapshot([wireCall("c1", .outgoing, .established)]))
        #expect(
            recorder.events == [.fulfilled(end.id), .command(.request(.callHangup(callId: "c1")))])
        #expect(coordinator.call(forCallId: "c1") == nil)
    }

    @Test func endingARingingCallDeclinesIt() throws {
        let ringing = snapshot([wireCall("c1", .incoming, .incoming)])
        coordinator.stateChanged(ringing)
        guard case .incoming(let call, _) = recorder.events.first else {
            throw MissingEvent()
        }
        recorder.clear()
        let end = CallAction(call: call, kind: .end)
        coordinator.perform(end)
        coordinator.stateChanged(ringing)
        #expect(
            recorder.events == [.fulfilled(end.id), .command(.request(.callDecline(callId: "c1")))])
    }

    @Test func endDuringAnInFlightDialHangsUpOnceTheCoreNamesTheCall() throws {
        coordinator.audioSessionActivated()
        let start = CallAction(call: UUID(), kind: .start(accountId: "a1", target: "200"))
        coordinator.perform(start)
        let end = CallAction(call: start.call, kind: .end)
        coordinator.perform(end)
        let id = try #require(recorder.id(of: dial()))
        coordinator.commandCompleted(id, outcome: .succeeded(dialled))
        #expect(
            recorder.events == [
                .startedConnecting(start.call), .command(dial()), .fulfilled(end.id),
                .failed(start.id), .command(.request(.callHangup(callId: "c1"))),
            ])
    }

    @Test func dialAnsweredAfterTheCallVanishedEndsIt() throws {
        coordinator.audioSessionActivated()
        let start = CallAction(call: UUID(), kind: .start(accountId: "a1", target: "200"))
        coordinator.perform(start)
        coordinator.stateChanged(snapshot([wireCall("c1", .outgoing, .calling)]))
        coordinator.stateChanged(snapshot([]))
        let id = try #require(recorder.id(of: dial()))
        coordinator.commandCompleted(id, outcome: .succeeded(dialled))
        #expect(recorder.events.suffix(2) == [.fulfilled(start.id), .ended(start.call, .failed)])
        #expect(coordinator.callCount == 0)
    }

    @Test func dialAnsweredBeforeItsCallsSliceWaitsForTheCall() throws {
        coordinator.audioSessionActivated()
        let start = CallAction(call: UUID(), kind: .start(accountId: "a1", target: "200"))
        coordinator.perform(start)
        let id = try #require(recorder.id(of: dial()))
        coordinator.commandCompleted(id, outcome: .succeeded(dialled))
        coordinator.stateChanged(snapshot([]))
        #expect(coordinator.callId(for: start.call) == "c1")
        coordinator.stateChanged(snapshot([wireCall("c1", .outgoing, .calling)]))
        coordinator.stateChanged(snapshot([]))
        #expect(recorder.events.last == .ended(start.call, .failed))
        #expect(!recorder.commands.contains(.request(.callHangup(callId: "c1"))))
    }

    @Test func failedAnswerHangsUpTheCallInTheCore() throws {
        coordinator.stateChanged(snapshot([wireCall("c1", .incoming, .incoming)]))
        guard case .incoming(let call, _) = recorder.events.first else {
            throw MissingEvent()
        }
        coordinator.audioSessionActivated()
        recorder.clear()
        let answer = CallAction(call: call, kind: .answer)
        coordinator.perform(answer)
        let id = try #require(recorder.id(of: .request(.callAnswer(callId: "c1"))))
        coordinator.commandCompleted(id, outcome: .failed(.code(.unavailable)))
        #expect(
            recorder.events == [
                .command(.request(.callAnswer(callId: "c1"))), .failed(answer.id),
                .ended(call, .failed), .command(.request(.callHangup(callId: "c1"))),
            ])
    }

    @Test func answerOfAVanishedCallHangsUpNothing() throws {
        coordinator.stateChanged(snapshot([wireCall("c1", .incoming, .incoming)]))
        guard case .incoming(let call, _) = recorder.events.first else {
            throw MissingEvent()
        }
        coordinator.audioSessionActivated()
        coordinator.perform(CallAction(call: call, kind: .answer))
        let id = try #require(recorder.id(of: .request(.callAnswer(callId: "c1"))))
        coordinator.commandCompleted(id, outcome: .failed(.code(.notFound)))
        #expect(recorder.commands == [.request(.callAnswer(callId: "c1"))])
        #expect(coordinator.callCount == 0)
    }

    @Test func callKitRefusingAnIncomingCallDeclinesItAsBusyOnce() throws {
        let ringing = snapshot([wireCall("c1", .incoming, .incoming)])
        coordinator.stateChanged(ringing)
        guard case .incoming(let call, _) = recorder.events.first else {
            throw MissingEvent()
        }
        recorder.clear()
        coordinator.callKitRejected(call)
        coordinator.stateChanged(ringing)
        #expect(recorder.events == [.command(.request(.callDecline(callId: "c1", busy: true)))])
        #expect(coordinator.callCount == 0)
    }

    @Test func callKitRefusingAConsultationCallSendsNothingToTheCore() throws {
        _ = try establishedOutgoing()
        let consulting = snapshot([
            wireCall("c1", .outgoing, .established, media: .held),
            wireCall("c2", .outgoing, .calling, consultFor: "c1"),
        ])
        coordinator.stateChanged(consulting)
        guard case .requestOutgoing(let consult, _) = recorder.events.last else {
            throw MissingEvent()
        }
        recorder.clear()
        coordinator.callKitRejected(consult)
        coordinator.stateChanged(consulting)
        #expect(recorder.events.isEmpty)
        #expect(coordinator.call(forCallId: "c2") == nil)
    }

    @Test func resetEndsEveryCallInTheCore() throws {
        _ = try establishedOutgoing()
        coordinator.stateChanged(
            snapshot([
                wireCall("c1", .outgoing, .established), wireCall("c2", .incoming, .incoming),
            ]))
        recorder.clear()
        coordinator.reset()
        #expect(
            recorder.events == [
                .command(.request(.callHangup(callId: "c1"))),
                .command(.request(.callDecline(callId: "c2"))),
            ])
        #expect(coordinator.callCount == 0)
        #expect(!coordinator.audioActive)
    }
}
