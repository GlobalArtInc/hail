#if DEBUG
    import HailModel

    enum MockState {
        static let domain = "hail.example.com"
        static let organisation = "Example Corp"
        static let user = WireUser(name: "Ana Ribeiro", email: "ana.ribeiro@example.com")
        static let avatarUser = WireUser(
            id: "u-ana", name: "Ana Ribeiro", email: "ana.ribeiro@example.com",
            avatar: "h0a1b2c3d4e5f6071")

        static func base() -> WireState {
            WireState(
                core: CoreWire(status: .running, dataDirReady: true),
                secretStore: WireSecretStore(backend: .dataProtectionKeychain, reason: nil),
                session: WireSession(
                    kind: .noSession, revoked: false, server: nil, reachable: true),
                user: nil,
                signIn: WireSignIn(
                    step: .address, address: "", domain: nil, organisation: nil, methods: [],
                    challenge: nil, failure: nil, requiredVersion: nil, busy: false),
                accounts: [],
                manualPolicy: .allow,
                calls: [],
                lastCallFailure: nil,
                doNotDisturb: false,
                audio: WireAudio(
                    available: true, inputs: [], outputs: [],
                    capture: WireRole(choice: "default", active: nil),
                    playback: WireRole(choice: "default", active: nil),
                    ring: WireRole(choice: "default", active: nil)),
                diagnostics: WireDiagnostics(
                    trace: WireTrace(on: false, expiresAtMs: nil), stats: [:]),
                history: WireHistory(rev: 0, seenUntilMs: 0))
        }

        static func server(devMode: Bool) -> WireServer {
            WireServer(domain: domain, name: organisation, devMode: devMode)
        }

        static func session(kind: WireSessionKind, devMode: Bool) -> WireSession {
            WireSession(
                kind: kind, revoked: false, server: server(devMode: devMode), reachable: true)
        }

        static let passwordMethod = WireMethod(id: "password", label: "Password", kind: .challenge)

        static func methods(failure: WireSignInFailure?) -> WireSignIn {
            WireSignIn(
                step: .methods, address: "ana.ribeiro@example.com", domain: domain,
                organisation: organisation, methods: [passwordMethod], challenge: nil,
                failure: failure, requiredVersion: nil, busy: false)
        }

        static let fields = [
            WireField(
                name: "username", label: "Username", kind: .text, required: true, options: nil),
            WireField(
                name: "password", label: "Password", kind: .secret, required: true, options: nil),
        ]

        static let extraFields = [
            WireField(
                name: "code", label: "Verification code", kind: .otp, required: true, options: nil),
            WireField(
                name: "site", label: "Site", kind: .choice, required: true,
                options: [
                    WireChoiceOption(value: "lisbon", label: "Lisbon"),
                    WireChoiceOption(value: "porto", label: "Porto"),
                    WireChoiceOption(value: "faro", label: "Faro"),
                ]),
            WireField(
                name: "team", label: "Team", kind: .choice, required: true,
                options: [
                    WireChoiceOption(value: "sales", label: "Sales"),
                    WireChoiceOption(value: "support", label: "Support"),
                    WireChoiceOption(value: "billing", label: "Billing"),
                    WireChoiceOption(value: "legal", label: "Legal"),
                    WireChoiceOption(value: "ops", label: "Operations"),
                    WireChoiceOption(value: "people", label: "People"),
                ]),
        ]

        static func challenge(error: String?, fields: [WireField] = MockState.fields) -> WireSignIn
        {
            WireSignIn(
                step: .challenge, address: "ana.ribeiro@example.com", domain: domain,
                organisation: organisation, methods: [passwordMethod],
                challenge: WireChallenge(
                    stepId: "password-1", message: nil,
                    error: error.map { WireStepError(code: "invalid_credentials", message: $0) },
                    fields: fields),
                failure: nil, requiredVersion: nil, busy: false)
        }

        static func accounts(registered: Bool) -> [WireAccount] {
            [
                WireAccount(
                    id: "acc-sales-line", kind: .provisioned, label: "Sales line",
                    address: "2001@pbx.example.com", authUser: nil, locked: true,
                    status: .registered, manual: nil),
                WireAccount(
                    id: "acc-sales-queue", kind: .provisioned, label: "Sales queue",
                    address: "2000@pbx.example.com", authUser: nil, locked: true,
                    status: registered ? .registered : .registering, manual: nil),
            ]
        }

        static func signedIn(devMode: Bool) -> WireState {
            var state = base()
            state.session = session(kind: .signedIn, devMode: devMode)
            state.user = user
            state.accounts =
                accounts(registered: true) + [
                    WireAccount(
                        id: "acc-personal", kind: .manual, label: "Personal",
                        address: "ana@sip.example.org", authUser: nil, locked: false,
                        status: .registered,
                        manual: WireManualDetails(
                            displayName: nil, username: "ana", authUser: nil,
                            domain: "sip.example.org", port: nil, transport: .auto, srtp: .optional)
                    )
                ]
            return state
        }
    }
#endif
