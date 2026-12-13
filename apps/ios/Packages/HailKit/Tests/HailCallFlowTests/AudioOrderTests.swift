import Foundation
import HailCallFlow
import HailModel
import Testing

@MainActor
struct AudioOrderTests {
    let recorder = Recorder()
    let coordinator: CallCoordinator

    init() {
        coordinator = CallCoordinator(sink: recorder, reporter: recorder)
    }

    private func ringing() throws -> UUID {
        coordinator.stateChanged(snapshot([wireCall("c1", .incoming, .incoming)]))
        guard case .incoming(let call, _) = recorder.events.first else {
            throw MissingEvent()
        }
        return call
    }

    private func establishedOutgoing() throws -> UUID {
        let call = UUID()
        coordinator.perform(CallAction(call: call, kind: .start(accountId: "a1", target: "200")))
        coordinator.audioSessionActivated()
        let id = try #require(recorder.id(of: dial()))
        coordinator.commandCompleted(id, outcome: .succeeded(dialled))
        coordinator.stateChanged(snapshot([wireCall("c1", .outgoing, .established)]))
        return call
    }

    @Test func outgoingCallReportsConnectingAndDialsOnlyAfterActivation() {
        let start = CallAction(call: UUID(), kind: .start(accountId: "a1", target: "200"))
        coordinator.perform(start)
        #expect(recorder.events == [.fulfilled(start.id), .startedConnecting(start.call)])
        coordinator.audioSessionActivated()
        #expect(
            recorder.events == [
                .fulfilled(start.id), .startedConnecting(start.call), .command(dial()),
            ])
    }

    @Test func answerBeforeActivationSendsOneAnswerAfterIt() throws {
        let call = try ringing()
        let answer = CallAction(call: call, kind: .answer)
        coordinator.perform(answer)
        #expect(recorder.commands.isEmpty)
        #expect(recorder.events.last == .fulfilled(answer.id))
        coordinator.audioSessionActivated()
        #expect(recorder.commands == [.request(.callAnswer(callId: "c1"))])
    }

    @Test func activationBeforeAnswerSendsTheAnswerAtOnce() throws {
        let call = try ringing()
        coordinator.audioSessionActivated()
        #expect(recorder.commands.isEmpty)
        let answer = CallAction(call: call, kind: .answer)
        coordinator.perform(answer)
        #expect(recorder.commands == [.request(.callAnswer(callId: "c1"))])
        let id = try #require(recorder.id(of: .request(.callAnswer(callId: "c1"))))
        coordinator.commandCompleted(id, outcome: .succeeded(.null))
        #expect(recorder.events.last == .fulfilled(answer.id))
        #expect(recorder.commands.count == 1)
    }

    @Test func secondCallWithAnActiveSessionDialsAtOnce() throws {
        _ = try establishedOutgoing()
        recorder.clear()
        let second = CallAction(call: UUID(), kind: .start(accountId: "a1", target: "201"))
        coordinator.perform(second)
        #expect(recorder.events == [.startedConnecting(second.call), .command(dial("201"))])
        let id = try #require(recorder.id(of: dial("201")))
        coordinator.commandCompleted(id, outcome: .succeeded(.object(["callId": .string("c2")])))
        #expect(recorder.events.last == .fulfilled(second.id))
        #expect(coordinator.callId(for: second.call) == "c2")
    }

    @Test func deactivationMidCallStopsAudioAndActivationRestoresItWithoutRedialling() throws {
        _ = try establishedOutgoing()
        recorder.clear()
        coordinator.audioSessionDeactivated()
        #expect(recorder.commands == [.audioSession(active: false)])
        coordinator.audioSessionActivated()
        #expect(recorder.commands == [.audioSession(active: false), .audioSession(active: true)])
    }
}
