#if DEBUG
    import HailModel

    @MainActor
    final class MockCallActions: CallActions {
        private let store: Store

        init(store: Store) {
            self.store = store
        }

        func dial(accountId: String, target: String) async throws(CoreFailure) {
            _ = try await store.execute(.callDial(accountId: accountId, target: target))
        }
    }
#endif
