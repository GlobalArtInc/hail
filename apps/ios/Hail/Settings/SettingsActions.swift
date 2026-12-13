import HailModel
import SwiftUI

@MainActor
protocol SettingsActions: AnyObject {
    func setDoNotDisturb(_ enabled: Bool) async throws(CoreFailure)
    func clearHistory() async throws(CoreFailure)
    func createAccount(_ input: ManualInput) async throws(CoreFailure)
    func updateAccount(id: String, input: ManualInput) async throws(CoreFailure)
    func deleteAccount(id: String) async throws(CoreFailure)
    func acknowledgeRevoked() async throws(CoreFailure)
}

extension EnvironmentValues {
    @Entry var settingsActions: any SettingsActions = UnavailableSettingsActions()
}

@MainActor
final class UnavailableSettingsActions: SettingsActions {
    nonisolated init() {}

    func setDoNotDisturb(_ enabled: Bool) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func clearHistory() async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func createAccount(_ input: ManualInput) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func updateAccount(id: String, input: ManualInput) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func deleteAccount(id: String) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func acknowledgeRevoked() async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }
}

@MainActor
final class StoreSettingsActions: SettingsActions {
    private let store: Store

    init(store: Store) {
        self.store = store
    }

    func setDoNotDisturb(_ enabled: Bool) async throws(CoreFailure) {
        _ = try await store.execute(.callSetDnd(enabled: enabled))
    }

    func clearHistory() async throws(CoreFailure) {
        _ = try await store.execute(.historyClear)
    }

    func createAccount(_ input: ManualInput) async throws(CoreFailure) {
        _ = try await store.execute(.manualCreate(input))
    }

    func updateAccount(id: String, input: ManualInput) async throws(CoreFailure) {
        _ = try await store.execute(.manualUpdate(id: id, input: input))
    }

    func deleteAccount(id: String) async throws(CoreFailure) {
        _ = try await store.execute(.manualDelete(id: id))
    }

    func acknowledgeRevoked() async throws(CoreFailure) {
        _ = try await store.execute(.sessionAckRevoked)
    }
}

extension AppModel {
    var settingsActions: any SettingsActions {
        StoreSettingsActions(store: store)
    }
}
