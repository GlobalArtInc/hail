#if DEBUG
    import HailModel

    @MainActor
    final class MockCallActions: CallActions {
        private let store: Store

        let settingUpCall = false

        func takeEndedByPerson() -> Set<String> {
            []
        }

        init(store: Store) {
            self.store = store
        }

        func dial(accountId: String, target: String) async throws(CoreFailure) {
            _ = try await store.execute(.callDial(accountId: accountId, target: target))
        }

        func answer(callId: String) async throws(CoreFailure) {
            _ = try await store.execute(.callAnswer(callId: callId))
        }

        func end(callId: String) async throws(CoreFailure) {
            _ = try await store.execute(.callHangup(callId: callId))
        }

        func setHeld(callId: String, held: Bool) async throws(CoreFailure) {
            _ = try await store.execute(
                held ? .callHold(callId: callId) : .callResume(callId: callId))
        }

        func setMuted(callId: String, muted: Bool) async throws(CoreFailure) {
            _ = try await store.execute(.callSetMute(callId: callId, muted: muted))
        }

        func sendDigits(callId: String, digits: String) async throws(CoreFailure) {
            _ = try await store.execute(.callDtmf(callId: callId, digits: digits))
        }

        func transferBlind(callId: String, target: String) async throws(CoreFailure) {
            _ = try await store.execute(.callTransferBlind(callId: callId, target: target))
        }

        func startConsult(callId: String, accountId: String, target: String)
            async throws(CoreFailure)
        {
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
    }
#endif
