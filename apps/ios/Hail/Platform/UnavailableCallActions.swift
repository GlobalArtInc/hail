import HailModel

@MainActor
final class UnavailableCallActions: CallActions {
    let settingUpCall = false

    func takeEndedByPerson() -> Set<String> {
        []
    }

    func dial(accountId: String, target: String) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func answer(callId: String) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func end(callId: String) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func setHeld(callId: String, held: Bool) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func setMuted(callId: String, muted: Bool) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func sendDigits(callId: String, digits: String) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func transferBlind(callId: String, target: String) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func startConsult(callId: String, accountId: String, target: String) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func completeTransfer(callId: String) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func cancelConsult(callId: String) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func acceptTransferRequest(transferId: String) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func rejectTransferRequest(transferId: String) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }
}
