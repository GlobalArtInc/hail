import Foundation
import Testing

@testable import CallFlow

struct EngineFailure: Error {}

@MainActor
final class FakeEngine: CallEngine {
    var commands: [String] = []
    var failDial = false

    func register() throws {
        commands.append("register")
    }

    func dial(_ uri: String) throws {
        if failDial {
            throw EngineFailure()
        }
        commands.append("dial \(uri)")
    }

    func answer() throws {
        commands.append("answer")
    }

    func hangup() throws {
        commands.append("hangup")
    }

    func setHold(_ held: Bool) throws {
        commands.append("hold \(held)")
    }

    var audioCommands: [String] {
        commands.filter { $0.hasPrefix("dial") || $0 == "answer" }
    }
}

@MainActor
final class FakeReporter: CallReporter {
    var reports: [String] = []

    func reportOutgoingStartedConnecting(_ id: UUID) {
        reports.append("connecting")
    }

    func reportOutgoingConnected(_ id: UUID) {
        reports.append("connected")
    }

    func reportEnded(_ id: UUID, reason: CallEndReason) {
        reports.append("ended \(reason)")
    }
}

final class FakeClock: MonotonicClock, @unchecked Sendable {
    var value: TimeInterval = 100

    func now() -> TimeInterval {
        value
    }
}

@MainActor
struct CallCoordinatorTests {
    let engine = FakeEngine()
    let reporter = FakeReporter()
    let clock = FakeClock()
    let coordinator: CallCoordinator

    init() {
        coordinator = CallCoordinator(engine: engine, clock: clock)
        coordinator.reporter = reporter
    }

    @Test func outgoingCallDialsOnlyAfterTheAudioSessionIsActivated() {
        let id = UUID()
        #expect(coordinator.startRequested(id, uri: "sip:200@lab"))
        #expect(engine.audioCommands.isEmpty)
        coordinator.audioSessionActivated()
        #expect(engine.audioCommands == ["dial sip:200@lab"])
        #expect(reporter.reports == ["connecting"])
    }

    @Test func incomingAnswerWaitsForTheAudioSession() {
        let id = UUID()
        coordinator.incomingReported(id)
        coordinator.handle(.registered)
        coordinator.handle(.incoming(peer: "sip:100@lab"))
        #expect(coordinator.answerRequested(id))
        #expect(engine.audioCommands.isEmpty)
        coordinator.audioSessionActivated()
        #expect(engine.audioCommands == ["answer"])
    }

    @Test func answerWithAnActiveSessionWaitsForTheInvite() {
        let id = UUID()
        coordinator.incomingReported(id)
        #expect(coordinator.answerRequested(id))
        coordinator.audioSessionActivated()
        #expect(engine.audioCommands.isEmpty)
        coordinator.handle(.incoming(peer: "sip:100@lab"))
        #expect(engine.audioCommands == ["answer"])
    }

    @Test func inviteWithAnActiveSessionIsNotAnsweredUntilTheUserAnswers() {
        let id = UUID()
        coordinator.incomingReported(id)
        coordinator.audioSessionActivated()
        coordinator.handle(.incoming(peer: "sip:100@lab"))
        #expect(engine.audioCommands.isEmpty)
        #expect(coordinator.answerRequested(id))
        #expect(engine.audioCommands == ["answer"])
    }

    @Test func deactivatedSessionHoldsBackTheNextCall() {
        let first = UUID()
        #expect(coordinator.startRequested(first, uri: "sip:200@lab"))
        coordinator.audioSessionActivated()
        #expect(coordinator.endRequested(first))
        coordinator.audioSessionDeactivated()
        #expect(coordinator.startRequested(UUID(), uri: "sip:201@lab"))
        #expect(engine.audioCommands == ["dial sip:200@lab"])
    }

    @Test func failedDialEndsTheCallInCallKit() {
        engine.failDial = true
        #expect(coordinator.startRequested(UUID(), uri: "sip:200@lab"))
        coordinator.audioSessionActivated()
        #expect(reporter.reports == ["ended failed"])
        #expect(!coordinator.hasCall)
        #expect(coordinator.lastFailure != nil)
    }

    @Test func timelineMeasuresReportToRegisteredAndRinging() {
        coordinator.incomingReported(UUID())
        #expect(engine.commands == ["register"])
        clock.value = 101.5
        coordinator.handle(.registered)
        clock.value = 102.25
        coordinator.handle(.incoming(peer: "sip:100@lab"))
        #expect(coordinator.timeline.reportToRegisteredAndRinging == 2.25)
    }
}
