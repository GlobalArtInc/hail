#if DEBUG
    import HailModel

    enum MockLaunch {
        private static let backendFlag = "-HailBackend"
        private static let scenarioFlag = "-HailMockScenario"
        private static let tabFlag = "-HailMockTab"

        @MainActor
        static func model(arguments: [String]) -> AppModel? {
            guard value(of: backendFlag, in: arguments) == "mock" else {
                return nil
            }
            var scenario = MockScenario.address
            if let name = value(of: scenarioFlag, in: arguments) {
                guard let named = MockScenario(rawValue: name) else {
                    preconditionFailure("unknown mock scenario \(name)")
                }
                scenario = named
            }
            let backend = ScenarioBackend(
                initial: scenario.initialState, startFailure: scenario.startFailure,
                provisions: scenario == .setupLive)
            let coreLog = CoreLog()
            for record in scenario.coreLogRecords {
                coreLog.write(record: record)
            }
            let model = AppModel(
                backend: backend, coreLog: coreLog, audioRoutes: MockAudioRoutes(),
                diagnostics: MockDiagnostics()
            ) { MockCallActions(store: $0) }
            if let name = value(of: tabFlag, in: arguments) {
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

        private static func value(of flag: String, in arguments: [String]) -> String? {
            guard let index = arguments.firstIndex(of: flag), index + 1 < arguments.count else {
                return nil
            }
            return arguments[index + 1]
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
