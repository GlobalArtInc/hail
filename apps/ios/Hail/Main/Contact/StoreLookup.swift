import HailModel

@MainActor
final class StoreLookup: LookupService {
    private let store: Store

    init(store: Store) {
        self.store = store
    }

    func historyPage(cursor: String?) async throws(CoreFailure) -> WireHistoryPage {
        try await run(.historyPage(cursor: cursor), as: WireHistoryPage.self)
    }

    func deleteHistoryEntry(id: String) async throws(CoreFailure) {
        _ = try await store.execute(.historyDelete(id: id))
    }

    func markHistorySeen() async throws(CoreFailure) {
        _ = try await store.execute(.historyMarkSeen)
    }

    func searchDirectory(text: String, cursor: String?) async throws(CoreFailure)
        -> WireDirectoryResult
    {
        try await run(
            .directorySearch(text: text, cursor: cursor, limit: DirectoryModel.pageSize),
            as: WireDirectoryResult.self)
    }

    private func run<Value: Decodable>(_ request: Request, as type: Value.Type)
        async throws(CoreFailure) -> Value
    {
        let raw = try await store.execute(request)
        do {
            return try raw.decoded(as: type)
        } catch {
            throw CoreFailure.invalidResponse
        }
    }
}
