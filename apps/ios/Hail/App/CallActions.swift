import HailModel

@MainActor
protocol CallActions: AnyObject {
    func dial(accountId: String, target: String) async throws(CoreFailure)
}
