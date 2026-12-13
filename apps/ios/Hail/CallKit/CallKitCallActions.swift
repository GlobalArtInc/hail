import CallKit
import HailModel

@MainActor
final class CallKitCallActions: CallActions {
    private let store: Store
    private let adapter: CallKitAdapter

    init(store: Store, audioRoutes: any AudioRouteControlling) {
        self.store = store
        adapter = CallKitAdapter(store: store, audioRoutes: audioRoutes)
    }

    var settingUpCall: Bool {
        adapter.settingUpCall
    }

    func takeEndedByPerson() -> Set<String> {
        adapter.takeEndedByPerson()
    }

    func dial(accountId: String, target: String) async throws(CoreFailure) {
        try await adapter.dial(accountId: accountId, target: target)
    }

    func answer(callId: String) async throws(CoreFailure) {
        try await adapter.request(CXAnswerCallAction(call: try known(callId)))
    }

    func end(callId: String) async throws(CoreFailure) {
        guard let call = adapter.call(forCallId: callId) else {
            try await endOutsideCallKit(callId)
            return
        }
        try await adapter.request(CXEndCallAction(call: call))
    }

    func setHeld(callId: String, held: Bool) async throws(CoreFailure) {
        try await adapter.request(CXSetHeldCallAction(call: try known(callId), onHold: held))
    }

    func setMuted(callId: String, muted: Bool) async throws(CoreFailure) {
        try await adapter.request(CXSetMutedCallAction(call: try known(callId), muted: muted))
    }

    func sendDigits(callId: String, digits: String) async throws(CoreFailure) {
        try await adapter.request(
            CXPlayDTMFCallAction(call: try known(callId), digits: digits, type: .singleTone))
    }

    func transferBlind(callId: String, target: String) async throws(CoreFailure) {
        _ = try await store.execute(.callTransferBlind(callId: callId, target: target))
    }

    func startConsult(callId: String, accountId: String, target: String) async throws(CoreFailure) {
        _ = try await store.execute(
            .callConsultStart(callId: callId, accountId: accountId, target: target))
    }

    func completeTransfer(callId: String) async throws(CoreFailure) {
        _ = try await store.execute(.callTransferComplete(callId: callId))
    }

    func cancelConsult(callId: String) async throws(CoreFailure) {
        _ = try await store.execute(.callConsultCancel(callId: callId))
    }

    func acceptTransferRequest(transferId: String) async throws(CoreFailure) {
        _ = try await store.execute(.callTransferRequestAccept(transferId: transferId))
    }

    func rejectTransferRequest(transferId: String) async throws(CoreFailure) {
        _ = try await store.execute(.callTransferRequestReject(transferId: transferId))
    }

    private func known(_ callId: String) throws(CoreFailure) -> UUID {
        guard let call = adapter.call(forCallId: callId) else {
            throw CoreFailure.code(.notFound)
        }
        return call
    }

    private func endOutsideCallKit(_ callId: String) async throws(CoreFailure) {
        guard let call = store.state?.calls.first(where: { $0.id == callId }) else {
            throw CoreFailure.code(.notFound)
        }
        let ringing = call.direction == .incoming && call.phase == .incoming
        _ = try await store.execute(
            ringing ? .callDecline(callId: callId) : .callHangup(callId: callId))
    }
}
