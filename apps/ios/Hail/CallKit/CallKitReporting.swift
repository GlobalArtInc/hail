import CallKit
import Foundation
import HailCallFlow
import os

@MainActor
final class CallKitReporting: CallKitReporter {
    nonisolated static let logger = Logger(subsystem: CoreLog.subsystem, category: "callkit")

    let provider: CXProvider
    let controller = CXCallController(queue: .main)
    var refused: (@MainActor (UUID) -> Void)?
    private var actions: [UUID: CXAction] = [:]
    private var requested: [UUID: CallIdentity] = [:]

    init() {
        provider = CXProvider(
            configuration: Self.configuration(includeInRecents: Self.includeInRecents))
    }

    func track(_ action: CXAction) {
        actions[action.uuid] = action
    }

    func forget(_ action: UUID) {
        actions[action] = nil
    }

    func discardAll() {
        actions.removeAll()
        requested.removeAll()
    }

    func takeRequestedIdentity(_ call: UUID) -> CallIdentity? {
        requested.removeValue(forKey: call)
    }

    func reportNewIncomingCall(_ call: UUID, identity: CallIdentity) {
        refreshConfiguration()
        provider.reportNewIncomingCall(with: call, update: Self.update(identity)) {
            @Sendable [weak self] error in
            guard let error else {
                return
            }
            Task { @MainActor [weak self] in
                Self.logger.notice(
                    "CallKit did not show an incoming call: \(CallKitErrors.incomingRefusal(error), privacy: .public)"
                )
                self?.refused?(call)
            }
        }
    }

    func requestOutgoingCall(_ call: UUID, identity: CallIdentity) {
        refreshConfiguration()
        requested[call] = identity
        let handle = CXHandle(type: identity.handleKind.handleType, value: identity.handle)
        controller.request(CXTransaction(action: CXStartCallAction(call: call, handle: handle))) {
            @Sendable [weak self] error in
            guard let error else {
                return
            }
            Task { @MainActor [weak self] in
                Self.logger.error(
                    "CallKit refused an outgoing call the core started: \(CallKitErrors.transactionFailure(error).logCode, privacy: .public)"
                )
                self?.requested[call] = nil
                self?.refused?(call)
            }
        }
    }

    func reportOutgoingCallStartedConnecting(_ call: UUID) {
        provider.reportOutgoingCall(with: call, startedConnectingAt: nil)
    }

    func reportOutgoingCallConnected(_ call: UUID) {
        Self.logger.notice("an outgoing call connected")
        provider.reportOutgoingCall(with: call, connectedAt: nil)
    }

    func reportEnded(_ call: UUID, reason: CallEndReason) {
        requested[call] = nil
        let ended: CXCallEndedReason =
            switch reason {
            case .failed: .failed
            case .remoteEnded: .remoteEnded
            case .unanswered: .unanswered
            }
        Self.logger.notice("a call ended: \(String(describing: reason), privacy: .public)")
        provider.reportCall(with: call, endedAt: nil, reason: ended)
    }

    func fulfill(_ action: UUID) {
        guard let pending = actions.removeValue(forKey: action) else {
            Self.logger.error("an action to fulfill is no longer pending")
            return
        }
        pending.fulfill()
    }

    func fail(_ action: UUID) {
        guard let pending = actions.removeValue(forKey: action) else {
            Self.logger.error("an action to fail is no longer pending")
            return
        }
        Self.logger.notice("\(String(describing: type(of: pending)), privacy: .public) failed")
        pending.fail()
    }

    func updateIdentity(_ call: UUID, identity: CallIdentity) {
        provider.reportCall(with: call, updated: Self.update(identity))
    }

    func updateHeld(_ call: UUID, held: Bool) {
        request(CXSetHeldCallAction(call: call, onHold: held))
    }

    func updateMuted(_ call: UUID, muted: Bool) {
        request(CXSetMutedCallAction(call: call, muted: muted))
    }

    private func request(_ action: CXCallAction) {
        let name = String(describing: type(of: action))
        controller.request(CXTransaction(action: action)) { @Sendable error in
            guard let error else {
                return
            }
            Self.logger.error(
                "CallKit refused \(name, privacy: .public): \(CallKitErrors.transactionFailure(error).logCode, privacy: .public)"
            )
        }
    }

    func refreshConfiguration() {
        let include = Self.includeInRecents
        guard provider.configuration.includesCallsInRecents != include else {
            return
        }
        provider.configuration = Self.configuration(includeInRecents: include)
    }

    private static var includeInRecents: Bool {
        UserDefaults.standard.bool(forKey: PreferenceKey.includeCallsInRecents)
    }

    private static func configuration(includeInRecents: Bool) -> CXProviderConfiguration {
        let hail = CallKitConfiguration.hail
        let configuration = CXProviderConfiguration()
        configuration.supportsVideo = hail.supportsVideo
        configuration.maximumCallGroups = hail.maximumCallGroups
        configuration.maximumCallsPerCallGroup = hail.maximumCallsPerCallGroup
        configuration.supportedHandleTypes = Set(hail.handleKinds.map(\.handleType))
        configuration.includesCallsInRecents = includeInRecents
        return configuration
    }

    private static func update(_ identity: CallIdentity) -> CXCallUpdate {
        let hail = CallKitConfiguration.hail
        let update = CXCallUpdate()
        update.remoteHandle = CXHandle(type: identity.handleKind.handleType, value: identity.handle)
        update.localizedCallerName = identity.name
        update.supportsHolding = hail.supportsHolding
        update.supportsGrouping = hail.supportsGrouping
        update.supportsUngrouping = hail.supportsGrouping
        update.supportsDTMF = hail.supportsDTMF
        update.hasVideo = hail.supportsVideo
        return update
    }
}

extension CallHandleKind {
    var handleType: CXHandle.HandleType {
        switch self {
        case .phoneNumber: .phoneNumber
        case .generic: .generic
        }
    }
}
