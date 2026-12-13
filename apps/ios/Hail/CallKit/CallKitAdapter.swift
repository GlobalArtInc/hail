import AVFoundation
import CallKit
import Foundation
import HailCallFlow
import HailModel

@MainActor
final class CallKitAdapter: NSObject {
    private struct PendingDial {
        let accountId: String
        let target: String
    }

    private let reporting: CallKitReporting
    private let coordinator: CallCoordinator
    private let audioRoutes: any AudioRouteControlling
    private let starts = StartWaits()
    private let ringback = RingbackPlayer()
    private var dials: [UUID: PendingDial] = [:]
    private var fed: CallSnapshot?
    private var loggedFailure: CallFlowFailure?
    private var feeding: Task<Void, Never>?
    private var endedByPerson: Set<String> = []

    var settingUpCall: Bool {
        !starts.isEmpty
    }

    init(store: Store, audioRoutes: any AudioRouteControlling) {
        self.audioRoutes = audioRoutes
        let reporting = CallKitReporting()
        let sink = OrderedCommandSink { [weak store] request throws(CoreFailure) in
            guard let store else {
                CallKitReporting.logger.error(
                    "\(request.command, privacy: .public) was not sent: the core is gone")
                throw CoreFailure.code(.unavailable)
            }
            do throws(CoreFailure) {
                return try await store.execute(request)
            } catch {
                CallKitReporting.logger.error(
                    "\(request.command, privacy: .public) failed: \(error.logCode, privacy: .public)"
                )
                throw error
            }
        }
        let coordinator = CallCoordinator(sink: sink, reporter: reporting)
        self.reporting = reporting
        self.coordinator = coordinator
        super.init()
        sink.connect { [weak self] id, outcome in
            self?.input { $0.commandCompleted(id, outcome: outcome) }
        }
        reporting.refused = { [weak self] call in
            self?.input { $0.callKitRejected(call) }
        }
        starts.expired = { [weak self] call in
            self?.endUnplaced(call)
        }
        reporting.provider.setDelegate(self, queue: .main)
        let states = store.makeStates()
        feeding = Task { @MainActor [weak self] in
            for await state in states {
                guard let self else {
                    return
                }
                self.feed(state)
            }
        }
    }

    deinit {
        feeding?.cancel()
    }

    func takeEndedByPerson() -> Set<String> {
        defer { endedByPerson.removeAll() }
        return endedByPerson
    }

    func call(forCallId callId: String) -> UUID? {
        coordinator.call(forCallId: callId)
    }

    func dial(accountId: String, target: String) async throws(CoreFailure) {
        let call = UUID()
        guard starts.begin(call) else {
            CallKitReporting.logger.notice("a dial was refused while another one is being set up")
            throw CoreFailure.code(.busy)
        }
        reporting.refreshConfiguration()
        dials[call] = PendingDial(accountId: accountId, target: target)
        let handle = CXHandle(type: CallIdentity.kind(of: target).handleType, value: target)
        do throws(CoreFailure) {
            try await request(CXStartCallAction(call: call, handle: handle))
        } catch {
            dials[call] = nil
            starts.abandon(call)
            throw error
        }
        if case .failed(let failure) = await starts.wait(call) {
            throw failure.startFailure
        }
    }

    func request(_ action: CXCallAction) async throws(CoreFailure) {
        let name = String(describing: type(of: action))
        let refusal: (any Error)? = await withCheckedContinuation { continuation in
            reporting.controller.request(CXTransaction(action: action)) { @Sendable error in
                continuation.resume(returning: error)
            }
        }
        guard let refusal else {
            return
        }
        let failure = CallKitErrors.transactionFailure(refusal)
        CallKitReporting.logger.error(
            "CallKit refused \(name, privacy: .public): \(failure.logCode, privacy: .public)")
        throw failure
    }

    private func feed(_ state: WireState) {
        let snapshot = CallSnapshot(state)
        guard snapshot != fed else {
            return
        }
        fed = snapshot
        input { $0.stateChanged(snapshot) }
    }

    private func endUnplaced(_ call: UUID) {
        CallKitReporting.logger.error("a dial was not placed in time and ends")
        dials[call] = nil
        Task { [weak self] in
            do throws(CoreFailure) {
                try await self?.request(CXEndCallAction(call: call))
            } catch {
                CallKitReporting.logger.notice(
                    "the dial that was not placed in time had no CallKit call to end")
            }
        }
    }

    private func input(_ step: (CallCoordinator) -> Void) {
        let hadCalls = coordinator.callCount > 0
        step(coordinator)
        if let failure = coordinator.lastFailure, failure != loggedFailure {
            loggedFailure = failure
            CallKitReporting.logger.notice("call flow: \(failure.logText, privacy: .public)")
        }
        for (call, outcome) in coordinator.takeStartOutcomes() {
            starts.settle(call, outcome)
        }
        if hadCalls, coordinator.callCount == 0 {
            audioRoutes.allCallsEnded()
        }
        ringback.update(
            wanted: Ringback.wanted(
                calls: fed?.calls ?? [], audioActive: coordinator.audioActive))
    }

    private func perform(_ action: CXCallAction, _ kind: CallAction.Kind) {
        reporting.track(action)
        input { $0.perform(CallAction(id: action.uuid, call: action.callUUID, kind: kind)) }
    }

    private func start(_ action: CXStartCallAction) {
        let call = action.callUUID
        let kind: CallAction.Kind
        if let dial = dials.removeValue(forKey: call) {
            kind = .start(accountId: dial.accountId, target: dial.target)
        } else if coordinator.callId(for: call) != nil {
            kind = .start(accountId: "", target: action.handle.value)
        } else {
            CallKitReporting.logger.error("a start action for a call Hail did not place failed")
            action.fail()
            return
        }
        CallAudioCategory.prepare()
        perform(action, kind)
        if let identity = reporting.takeRequestedIdentity(call),
            coordinator.callId(for: call) != nil
        {
            reporting.updateIdentity(call, identity: identity)
        }
    }

    private func reset() {
        CallKitReporting.logger.notice("CallKit reset the provider")
        ringback.stop()
        reporting.discardAll()
        dials.removeAll()
        endedByPerson.removeAll()
        input { $0.reset() }
        starts.settleAll(.ended)
    }
}

extension CallKitAdapter: @MainActor CXProviderDelegate {
    func providerDidReset(_ provider: CXProvider) {
        reset()
    }

    func provider(_ provider: CXProvider, perform action: CXStartCallAction) {
        start(action)
    }

    func provider(_ provider: CXProvider, perform action: CXAnswerCallAction) {
        CallAudioCategory.prepare()
        perform(action, .answer)
    }

    func provider(_ provider: CXProvider, perform action: CXEndCallAction) {
        if let callId = coordinator.callId(for: action.callUUID) {
            endedByPerson.insert(callId)
        }
        perform(action, .end)
    }

    func provider(_ provider: CXProvider, perform action: CXSetHeldCallAction) {
        perform(action, .hold(action.isOnHold))
    }

    func provider(_ provider: CXProvider, perform action: CXSetMutedCallAction) {
        perform(action, .mute(action.isMuted))
    }

    func provider(_ provider: CXProvider, perform action: CXPlayDTMFCallAction) {
        guard action.type == .singleTone else {
            CallKitReporting.logger.notice("a DTMF action with a pause failed")
            action.fail()
            return
        }
        perform(action, .dtmf(action.digits))
    }

    func provider(_ provider: CXProvider, perform action: CXSetGroupCallAction) {
        action.fail()
    }

    func provider(_ provider: CXProvider, timedOutPerforming action: CXAction) {
        CallKitReporting.logger.error(
            "CallKit timed out \(String(describing: type(of: action)), privacy: .public)")
        reporting.forget(action.uuid)
    }

    func provider(_ provider: CXProvider, didActivate audioSession: AVAudioSession) {
        CallKitReporting.logger.notice("the audio session is active")
        input { $0.audioSessionActivated() }
        audioRoutes.audioSessionDidActivate()
    }

    func provider(_ provider: CXProvider, didDeactivate audioSession: AVAudioSession) {
        CallKitReporting.logger.notice("the audio session is inactive")
        ringback.stop()
        input { $0.audioSessionDeactivated() }
    }
}

extension CallFlowFailure {
    fileprivate var logText: String {
        switch self {
        case .unknownCall: "an action named an unknown call"
        case .notAllowed: "an action is not allowed in the call's state"
        case .tooManyCalls: "a third call was refused"
        case .commandFailed(let command, let failure): "\(command) failed: \(failure.logCode)"
        case .invalidAnswer(let command): "\(command) answered without a call id"
        case .unknownCommand: "an answer named an unknown command"
        case .callKitRejected: "CallKit refused a call"
        }
    }

    fileprivate var startFailure: CoreFailure {
        switch self {
        case .commandFailed(_, let failure): failure
        case .tooManyCalls, .callKitRejected: .code(.refused)
        case .unknownCall: .code(.notFound)
        case .notAllowed, .invalidAnswer, .unknownCommand: .code(.failed)
        }
    }
}
