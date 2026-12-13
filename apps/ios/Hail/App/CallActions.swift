import HailModel

@MainActor
protocol CallActions: AnyObject {
    var settingUpCall: Bool { get }
    func takeEndedByPerson() -> Set<String>
    func dial(accountId: String, target: String) async throws(CoreFailure)
    func answer(callId: String) async throws(CoreFailure)
    func end(callId: String) async throws(CoreFailure)
    func setHeld(callId: String, held: Bool) async throws(CoreFailure)
    func setMuted(callId: String, muted: Bool) async throws(CoreFailure)
    func sendDigits(callId: String, digits: String) async throws(CoreFailure)
    func transferBlind(callId: String, target: String) async throws(CoreFailure)
    func startConsult(callId: String, accountId: String, target: String) async throws(CoreFailure)
    func completeTransfer(callId: String) async throws(CoreFailure)
    func cancelConsult(callId: String) async throws(CoreFailure)
    func acceptTransferRequest(transferId: String) async throws(CoreFailure)
    func rejectTransferRequest(transferId: String) async throws(CoreFailure)
}
