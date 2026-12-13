import HailModel

@MainActor
final class UnavailableCallActions: CallActions {
    func dial(accountId: String, target: String) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }
}
