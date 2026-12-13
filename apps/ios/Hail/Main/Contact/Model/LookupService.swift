import HailModel
import os

enum LookupLog {
    static let logger = Logger(subsystem: "dev.globalart.hail", category: "lookup")
}

@MainActor
protocol LookupService: AnyObject {
    func historyPage(cursor: String?) async throws(CoreFailure) -> WireHistoryPage
    func deleteHistoryEntry(id: String) async throws(CoreFailure)
    func markHistorySeen() async throws(CoreFailure)
    func searchDirectory(text: String, cursor: String?) async throws(CoreFailure)
        -> WireDirectoryResult
}
