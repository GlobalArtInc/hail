@preconcurrency import AVFAudio
@preconcurrency import CallKit
import CallFlow
import Foundation
import HailSpikeEngine
import os

public struct SpikeBusyError: Error {}

@MainActor
public final class SpikeCallProvider: NSObject {
    private let provider: CXProvider
    private let controller = CXCallController()
    private let engine: BaresipEngine
    private let log = Logger(subsystem: "dev.globalart.hail.spike", category: "callkit")

    public let coordinator: CallCoordinator

    public init(account: SpikeAccount) {
        let configuration = CXProviderConfiguration()
        configuration.supportsVideo = false
        configuration.maximumCallGroups = 1
        configuration.maximumCallsPerCallGroup = 1
        configuration.supportedHandleTypes = [.generic]
        configuration.includesCallsInRecents = false
        provider = CXProvider(configuration: configuration)
        engine = BaresipEngine(account: account)
        coordinator = CallCoordinator(engine: engine)
        super.init()
        coordinator.reporter = self
        engine.onEvent = { [weak self] event in
            guard let self else {
                return
            }
            coordinator.handle(event)
            switch event {
            case .registrationFailed, .commandFailed:
                logFailure()
            default:
                break
            }
        }
        provider.setDelegate(self, queue: nil)
    }

    @discardableResult
    public func reportIncomingCall(from handle: String, completion: @escaping @MainActor (Error?) -> Void) -> UUID? {
        guard !coordinator.hasCall else {
            completion(SpikeBusyError())
            return nil
        }
        let id = UUID()
        let update = CXCallUpdate()
        update.remoteHandle = CXHandle(type: .generic, value: handle)
        update.hasVideo = false
        coordinator.incomingReported(id)
        provider.reportNewIncomingCall(with: id, update: update) { [weak self] error in
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    if let error {
                        _ = self?.coordinator.endRequested(id)
                        self?.log.error("CallKit refused the incoming call: \(error.localizedDescription, privacy: .public)")
                    }
                    completion(error)
                }
            }
        }
        return id
    }

    @discardableResult
    public func startOutgoingCall(to uri: String, completion: @escaping @MainActor (Error?) -> Void) -> UUID {
        let id = UUID()
        request(CXStartCallAction(call: id, handle: CXHandle(type: .generic, value: uri)), completion: completion)
        return id
    }

    public func endCall(_ id: UUID, completion: @escaping @MainActor (Error?) -> Void) {
        request(CXEndCallAction(call: id), completion: completion)
    }

    public func setHeld(_ id: UUID, held: Bool, completion: @escaping @MainActor (Error?) -> Void) {
        request(CXSetHeldCallAction(call: id, onHold: held), completion: completion)
    }

    public func shutdown() throws {
        try engine.stop()
    }

    private func request(_ action: CXCallAction, completion: @escaping @MainActor (Error?) -> Void) {
        controller.request(CXTransaction(action: action)) { error in
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    completion(error)
                }
            }
        }
    }

    private func configureAudioSession() -> Bool {
        do {
            try AVAudioSession.sharedInstance().setCategory(.playAndRecord, mode: .voiceChat)
            return true
        } catch {
            log.error("audio session category failed: \(error.localizedDescription, privacy: .public)")
            return false
        }
    }

    private func finish(_ action: CXAction, accepted: Bool) {
        if accepted {
            action.fulfill()
        } else {
            logFailure()
            action.fail()
        }
    }

    private func logFailure() {
        if let failure = coordinator.lastFailure {
            log.error("\(failure, privacy: .public)")
        }
    }
}

extension SpikeCallProvider: @preconcurrency CXProviderDelegate {
    public func providerDidReset(_ provider: CXProvider) {
        coordinator.resetAll()
    }

    public func provider(_ provider: CXProvider, perform action: CXStartCallAction) {
        guard configureAudioSession() else {
            action.fail()
            return
        }
        finish(action, accepted: coordinator.startRequested(action.callUUID, uri: action.handle.value))
    }

    public func provider(_ provider: CXProvider, perform action: CXAnswerCallAction) {
        guard configureAudioSession() else {
            action.fail()
            return
        }
        finish(action, accepted: coordinator.answerRequested(action.callUUID))
    }

    public func provider(_ provider: CXProvider, perform action: CXEndCallAction) {
        finish(action, accepted: coordinator.endRequested(action.callUUID))
    }

    public func provider(_ provider: CXProvider, perform action: CXSetHeldCallAction) {
        finish(action, accepted: coordinator.holdRequested(action.callUUID, held: action.isOnHold))
    }

    public func provider(_ provider: CXProvider, didActivate audioSession: AVAudioSession) {
        coordinator.audioSessionActivated()
    }

    public func provider(_ provider: CXProvider, didDeactivate audioSession: AVAudioSession) {
        coordinator.audioSessionDeactivated()
    }
}

extension SpikeCallProvider: CallReporter {
    public func reportOutgoingStartedConnecting(_ id: UUID) {
        provider.reportOutgoingCall(with: id, startedConnectingAt: nil)
    }

    public func reportOutgoingConnected(_ id: UUID) {
        provider.reportOutgoingCall(with: id, connectedAt: nil)
    }

    public func reportEnded(_ id: UUID, reason: CallEndReason) {
        let mapped: CXCallEndedReason
        switch reason {
        case .failed:
            mapped = .failed
        case .remoteEnded:
            mapped = .remoteEnded
        }
        provider.reportCall(with: id, endedAt: nil, reason: mapped)
    }
}
