import Foundation
import Testing

@testable import CallFlow

@MainActor
struct CallLifecycleTests {
    let engine = FakeEngine()
    let reporter = FakeReporter()
    let coordinator: CallCoordinator

    init() {
        coordinator = CallCoordinator(engine: engine, clock: FakeClock())
        coordinator.reporter = reporter
    }

    private func establishedOutgoingCall() -> UUID {
        let id = UUID()
        _ = coordinator.startRequested(id, uri: "sip:200@lab")
        coordinator.audioSessionActivated()
        coordinator.handle(.established)
        return id
    }

    @Test func outgoingCallRegistersAndReportsConnected() {
        _ = establishedOutgoingCall()
        #expect(engine.commands == ["register", "dial sip:200@lab"])
        #expect(reporter.reports == ["connecting", "connected"])
    }

    @Test func remoteHangupEndsTheCallKitCall() {
        let id = establishedOutgoingCall()
        coordinator.handle(.closed(reason: "bye"))
        #expect(reporter.reports.last == "ended remoteEnded")
        #expect(!coordinator.hasCall)
        #expect(!engine.commands.contains("hangup"))
        #expect(!coordinator.endRequested(id))
    }

    @Test func holdAndResumeReachTheEngine() {
        let id = establishedOutgoingCall()
        #expect(coordinator.holdRequested(id, held: true))
        #expect(coordinator.holdRequested(id, held: false))
        #expect(engine.commands.suffix(2) == ["hold true", "hold false"])
    }

    @Test func holdBeforeTheEngineStartedIsRefused() {
        let id = UUID()
        _ = coordinator.startRequested(id, uri: "sip:200@lab")
        #expect(!coordinator.holdRequested(id, held: true))
        #expect(!engine.commands.contains { $0.hasPrefix("hold") })
    }

    @Test func endBeforeTheAudioSessionSendsNoHangup() {
        let id = UUID()
        _ = coordinator.startRequested(id, uri: "sip:200@lab")
        #expect(coordinator.endRequested(id))
        #expect(engine.commands == ["register"])
        #expect(!coordinator.hasCall)
    }

    @Test func endingAnUnansweredInviteRejectsIt() {
        let id = UUID()
        coordinator.incomingReported(id)
        coordinator.handle(.incoming(peer: "sip:100@lab"))
        #expect(coordinator.endRequested(id))
        #expect(engine.commands == ["register", "hangup"])
    }

    @Test func secondCallIsRefusedAndTheFirstKept() {
        let first = UUID()
        let second = UUID()
        _ = coordinator.startRequested(first, uri: "sip:200@lab")
        #expect(!coordinator.startRequested(UUID(), uri: "sip:201@lab"))
        coordinator.incomingReported(second)
        #expect(reporter.reports == ["ended failed"])
        coordinator.audioSessionActivated()
        #expect(engine.audioCommands == ["dial sip:200@lab"])
    }

    @Test func resetForgetsTheActiveAudioSession() {
        _ = establishedOutgoingCall()
        coordinator.resetAll()
        #expect(!coordinator.hasCall)
        #expect(coordinator.startRequested(UUID(), uri: "sip:201@lab"))
        #expect(engine.audioCommands == ["dial sip:200@lab"])
    }
}
