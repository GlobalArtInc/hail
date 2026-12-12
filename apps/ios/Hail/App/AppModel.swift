import Foundation
import HailModel
import Observation

@MainActor
@Observable
final class AppModel {
    let store: Store
    let callActions: any CallActions
    let signIn: SignInModel
    var setupDismissed = false
    var initialTab = MainTab.keypad
    var opensSettings = false

    init(backend: any CoreBackend, callActions: (Store) -> any CallActions) {
        let store = Store(backend: backend)
        self.store = store
        self.callActions = callActions(store)
        self.signIn = SignInModel(store: store)
    }

    static func launch() -> AppModel? {
        #if DEBUG
            return MockLaunch.model(arguments: ProcessInfo.processInfo.arguments)
        #else
            return nil
        #endif
    }

    func start() async {
        do {
            try await store.start()
        } catch {
            return
        }
    }

    func signOut() {
        signIn.signOut()
    }
}
