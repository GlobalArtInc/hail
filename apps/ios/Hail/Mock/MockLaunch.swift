#if DEBUG
    import Foundation
    import HailModel

    enum MockLaunch {
        private static let backendFlag = "-HailBackend"
        private static let scenarioFlag = "-HailMockScenario"
        private static let tabFlag = "-HailMockTab"

        @MainActor
        static func model(arguments: [String]) -> AppModel? {
            guard MockArguments.value(of: backendFlag, in: arguments) == "mock" else {
                return nil
            }
            UserDefaults.standard.removeObject(forKey: PreferenceKey.callFromAccountId)
            var scenario = MockScenario.address
            if let name = MockArguments.value(of: scenarioFlag, in: arguments) {
                guard let named = MockScenario(rawValue: name) else {
                    preconditionFailure("unknown mock scenario \(name)")
                }
                scenario = named
            }
            let backend = ScenarioBackend(
                initial: scenario.initialState, startFailure: scenario.startFailure,
                provisions: scenario == .setupLive, lookup: scenario.lookup)
            let coreLog = CoreLog()
            for record in scenario.coreLogRecords {
                coreLog.write(record: record)
            }
            if scenario.hasCallScript {
                Task { await backend.runCallScript(scenario) }
            }
            let model = AppModel(
                backend: backend, coreLog: coreLog,
                audioRoutes: CallMocks.routes(for: scenario) ?? MockAudioRoutes(),
                diagnostics: MockDiagnostics(),
                keyTones: { _ in SilentKeyTones() },
                avatars: MockAvatars()
            ) { MockCallActions(store: $0) }
            if let name = MockArguments.value(of: tabFlag, in: arguments) {
                if name == "settings" {
                    model.opensSettings = true
                } else if let tab = MainTab.allCases.first(where: { $0.mockName == name }) {
                    model.initialTab = tab
                } else {
                    preconditionFailure("unknown mock tab \(name)")
                }
            }
            return model
        }
    }

    extension MainTab {
        fileprivate var mockName: String {
            switch self {
            case .keypad: "keypad"
            case .favourites: "favourites"
            case .recents: "recents"
            case .directory: "directory"
            }
        }
    }
#endif
