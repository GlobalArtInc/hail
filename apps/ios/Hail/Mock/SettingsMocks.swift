#if DEBUG
    import Foundation
    import HailModel

    enum SettingsMockRoute {
        private static let flag = "-HailMockSettings"

        static var preset: SettingsLaunch.Preset {
            let arguments = ProcessInfo.processInfo.arguments
            guard let index = arguments.firstIndex(of: flag), index + 1 < arguments.count else {
                return SettingsLaunch.Preset()
            }
            return preset(named: arguments[index + 1])
        }

        static func preset(named name: String) -> SettingsLaunch.Preset {
            switch name {
            case "accounts":
                return SettingsLaunch.Preset(route: .accounts(.list))
            case "account-detail":
                return SettingsLaunch.Preset(route: .accountDetail("acc-sales-line"))
            case "account-static":
                return SettingsLaunch.Preset(route: .accountDetail("acc-sales-queue"))
            case "account-add":
                return SettingsLaunch.Preset(
                    route: .accounts(.add), formDraft: draft("ana@sip.example.org"),
                    formPassword: samplePassword)
            case "account-add-refused":
                return SettingsLaunch.Preset(
                    route: .accounts(.add), formDraft: draft("ana@sip.other.example"),
                    formPassword: samplePassword, formAutoSubmit: true)
            case "privacy":
                return SettingsLaunch.Preset(route: .privacy)
            case "about":
                return SettingsLaunch.Preset(route: .about)
            case "licences":
                return SettingsLaunch.Preset(route: .licences)
            case "network":
                return SettingsLaunch.Preset(route: .network)
            case "sign-out":
                return SettingsLaunch.Preset(confirmsSignOut: true)
            default:
                preconditionFailure("unknown mock settings route \(name)")
            }
        }

        private static let samplePassword = "mock-sample-secret"

        private static func draft(_ address: String) -> AccountDraft {
            var draft = AccountDraft()
            draft.label = "Personal"
            draft.address = address
            return draft
        }
    }

    enum SettingsMockConnections {
        static func connection(of id: String) -> AccountConnection? {
            switch id {
            case "acc-sales-line": .edge
            case "acc-sales-queue": .direct
            default: nil
            }
        }
    }

    enum SettingsMocks {
        static let allowedDomains = ["sip.example.org", "voip.partner.example"]

        static let personal = WireAccount(
            id: "acc-personal", kind: .manual, label: "Personal",
            address: "ana@sip.example.org", authUser: nil, locked: false,
            status: .registered,
            manual: WireManualDetails(
                displayName: nil, username: "ana", authUser: nil,
                domain: "sip.example.org", port: nil, transport: .auto, srtp: .optional))

        static func state(for scenario: MockScenario) -> WireState {
            var state = MockState.signedIn(devMode: false)
            switch scenario {
            case .settingsStandalone:
                state = MockState.base()
                state.session = WireSession(
                    kind: .personalOnly, revoked: false, server: nil, reachable: true)
                state.accounts = [personal]
            case .accountsDomains:
                state.manualPolicy = .allowDomains
            case .accountsDeny:
                state.manualPolicy = .deny
                state.accounts = MockState.accounts(registered: true) + [hidden]
            case .accountsViewOnly:
                state.manualPolicy = .viewOnly
            case .revoked:
                state.session.revoked = true
            default:
                break
            }
            return state
        }

        private static let hidden = WireAccount(
            id: "acc-personal", kind: .manual, label: "", address: "", authUser: nil,
            locked: false, status: .offByPolicy, manual: nil)
    }

    extension ScenarioBackend {
        func settingsExecute(_ request: Request) throws(CoreFailure) -> JSONValue {
            switch request {
            case .callSetDnd(let enabled):
                try publish(.doNotDisturb(enabled))
            case .manualCreate(let input):
                return try createManual(input)
            case .manualUpdate(let id, let input):
                try updateManual(id: id, input: input)
            case .manualDelete(let id):
                try deleteManual(id: id)
            case .sessionAckRevoked:
                try acknowledgeRevoked()
            default:
                break
            }
            return .null
        }

        private func requireChange(to domain: String) throws(CoreFailure) {
            switch state.manualPolicy {
            case .allow:
                return
            case .allowDomains:
                guard SettingsMocks.allowedDomains.contains(domain.lowercased()) else {
                    throw CoreFailure.code(.refused)
                }
            case .deny, .viewOnly, .unknown:
                throw CoreFailure.code(.refused)
            }
        }

        private func account(id: String, input: ManualInput) -> WireAccount {
            WireAccount(
                id: id, kind: .manual,
                label: input.label ?? input.domain,
                address: "\(input.username)@\(input.domain)", authUser: input.authUser,
                locked: false, status: .registered,
                manual: WireManualDetails(
                    displayName: input.displayName, username: input.username,
                    authUser: input.authUser, domain: input.domain.lowercased(),
                    port: input.port, transport: input.transport, srtp: input.srtp))
        }

        private func createManual(_ input: ManualInput) throws(CoreFailure) -> JSONValue {
            try requireChange(to: input.domain)
            guard input.password != nil else {
                throw CoreFailure.code(.invalidArgument)
            }
            let id = "acc-manual-\(state.accounts.count + 1)"
            try publish(.accounts(state.accounts + [account(id: id, input: input)]))
            return .object(["id": .string(id)])
        }

        private func updateManual(id: String, input: ManualInput) throws(CoreFailure) {
            guard
                let index = state.accounts.firstIndex(where: { $0.id == id && $0.kind == .manual })
            else {
                throw CoreFailure.code(.notFound)
            }
            try requireChange(to: input.domain)
            var accounts = state.accounts
            accounts[index] = account(id: id, input: input)
            try publish(.accounts(accounts))
        }

        private func deleteManual(id: String) throws(CoreFailure) {
            guard state.accounts.contains(where: { $0.id == id && $0.kind == .manual }) else {
                throw CoreFailure.code(.notFound)
            }
            if state.manualPolicy == .deny {
                throw CoreFailure.code(.refused)
            }
            try publish(.accounts(state.accounts.filter { $0.id != id }))
        }

        private func acknowledgeRevoked() throws(CoreFailure) {
            try publish(
                .session(
                    WireSession(kind: .personalOnly, revoked: false, server: nil, reachable: true)))
            try publish(.user(nil))
            try publish(.manualPolicy(.allow))
            try publish(.accounts(state.accounts.filter { $0.kind == .manual }))
        }
    }
#endif
