import Foundation
import HailModel
import Observation
import os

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

    private static let logger = Logger(subsystem: CoreLog.subsystem, category: "app")

    static func launch() -> AppModel {
        #if DEBUG
            if let mock = MockLaunch.model(arguments: ProcessInfo.processInfo.arguments) {
                return mock
            }
        #endif
        return AppModel(backend: RustBackend(browser: BrowserAuth())) { _ in
            UnavailableCallActions()
        }
    }

    func start() async {
        do {
            try await store.start()
        } catch {
            Self.logger.error("the core did not start: \(error.logCode, privacy: .public)")
        }
    }

    func signOut() {
        signIn.signOut()
    }
}
