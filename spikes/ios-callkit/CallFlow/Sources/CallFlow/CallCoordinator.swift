import Foundation

@MainActor
public final class CallCoordinator {
    private enum Direction: Equatable {
        case incoming
        case outgoing(uri: String)
    }

    private struct ActiveCall {
        let id: UUID
        let direction: Direction
        var answerRequested = false
        var invitePresent = false
        var engineStarted = false
    }

    private let engine: any CallEngine
    private let clock: any MonotonicClock
    private var call: ActiveCall?
    private var registered = false
    private var registering = false

    public weak var reporter: (any CallReporter)?
    public private(set) var audioActive = false
    public private(set) var timeline = CallTimeline()
    public private(set) var lastFailure: String?

    public init(engine: any CallEngine, clock: any MonotonicClock = SystemUptimeClock()) {
        self.engine = engine
        self.clock = clock
    }

    public var hasCall: Bool {
        call != nil
    }

    public func incomingReported(_ id: UUID) {
        guard call == nil else {
            lastFailure = "a call is already in progress"
            reporter?.reportEnded(id, reason: .failed)
            return
        }
        call = ActiveCall(id: id, direction: .incoming)
        startTimeline()
        ensureRegistered()
    }

    public func startRequested(_ id: UUID, uri: String) -> Bool {
        guard call == nil else {
            lastFailure = "a call is already in progress"
            return false
        }
        call = ActiveCall(id: id, direction: .outgoing(uri: uri))
        startTimeline()
        ensureRegistered()
        startAudioPathIfReady()
        return true
    }

    public func answerRequested(_ id: UUID) -> Bool {
        guard var current = call, current.id == id, current.direction == .incoming else {
            return false
        }
        current.answerRequested = true
        call = current
        startAudioPathIfReady()
        return true
    }

    public func endRequested(_ id: UUID) -> Bool {
        guard let current = call, current.id == id else {
            return false
        }
        call = nil
        if current.engineStarted || current.invitePresent {
            do {
                try engine.hangup()
            } catch {
                lastFailure = "hangup failed: \(error)"
            }
        }
        return true
    }

    public func holdRequested(_ id: UUID, held: Bool) -> Bool {
        guard let current = call, current.id == id, current.engineStarted else {
            return false
        }
        do {
            try engine.setHold(held)
            return true
        } catch {
            lastFailure = "hold failed: \(error)"
            return false
        }
    }

    public func resetAll() {
        if let current = call {
            _ = endRequested(current.id)
        }
        audioActive = false
    }

    public func audioSessionActivated() {
        audioActive = true
        if call != nil {
            timeline.audioActivated = clock.now()
        }
        startAudioPathIfReady()
    }

    public func audioSessionDeactivated() {
        audioActive = false
    }

    public func handle(_ event: EngineEvent) {
        switch event {
        case .registered:
            registered = true
            registering = false
            if call != nil, timeline.registered == nil {
                timeline.registered = clock.now()
            }
        case .registrationFailed(let reason):
            registered = false
            registering = false
            fail("registration failed: \(reason)")
        case .incoming:
            inviteArrived()
        case .ringing:
            if case .outgoing = call?.direction, timeline.ringing == nil {
                timeline.ringing = clock.now()
            }
        case .established:
            guard let current = call, current.engineStarted else {
                return
            }
            timeline.established = clock.now()
            if case .outgoing = current.direction {
                reporter?.reportOutgoingConnected(current.id)
            }
        case .closed:
            guard let current = call, current.engineStarted || current.invitePresent else {
                return
            }
            call = nil
            reporter?.reportEnded(current.id, reason: .remoteEnded)
        case .commandFailed(let command, let code):
            fail("\(command) failed with error \(code)")
        }
    }

    private func startTimeline() {
        timeline = CallTimeline()
        timeline.reported = clock.now()
        if registered {
            timeline.registered = timeline.reported
        }
    }

    private func ensureRegistered() {
        guard !registered, !registering else {
            return
        }
        do {
            try engine.register()
            registering = true
        } catch {
            fail("registration could not start: \(error)")
        }
    }

    private func inviteArrived() {
        guard var current = call, current.direction == .incoming, !current.invitePresent else {
            rejectUnexpectedInvite()
            return
        }
        current.invitePresent = true
        call = current
        timeline.ringing = clock.now()
        startAudioPathIfReady()
    }

    private func rejectUnexpectedInvite() {
        lastFailure = "an incoming call arrived that CallKit does not know about"
        do {
            try engine.hangup()
        } catch {
            lastFailure = "rejecting an unexpected incoming call failed: \(error)"
        }
    }

    private func startAudioPathIfReady() {
        guard audioActive, var current = call, !current.engineStarted else {
            return
        }
        do {
            switch current.direction {
            case .outgoing(let uri):
                try engine.dial(uri)
                current.engineStarted = true
                call = current
                reporter?.reportOutgoingStartedConnecting(current.id)
            case .incoming:
                guard current.answerRequested, current.invitePresent else {
                    return
                }
                try engine.answer()
                current.engineStarted = true
                call = current
            }
        } catch {
            fail("starting the call failed: \(error)")
        }
    }

    private func fail(_ message: String) {
        lastFailure = message
        guard let current = call else {
            return
        }
        call = nil
        reporter?.reportEnded(current.id, reason: .failed)
    }
}
