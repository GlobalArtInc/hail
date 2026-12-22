#if DEBUG
    import HailModel

    enum MockScenario: String, CaseIterable {
        case address
        case resolving
        case notFound = "not-found"
        case untrusted
        case password
        case passwordFields = "password-fields"
        case passwordHTTP = "password-http"
        case error
        case setup
        case setupHTTP = "setup-http"
        case setupWaiting = "setup-waiting"
        case setupLive = "setup-live"
        case main
        case mainNoAccounts = "main-no-accounts"
        case mainNoName = "main-no-name"
        case mainNoIdentity = "main-no-identity"
        case mainAvatars = "main-avatars"
        case mainDev = "main-dev"
        case mainEphemeral = "main-ephemeral"
        case mainConnecting = "main-connecting"
        case keypad
        case recents
        case recentsPaged = "recents-paged"
        case recentsEmpty = "recents-empty"
        case directory
        case settingsStandalone = "settings-standalone"
        case accountsDomains = "accounts-domains"
        case accountsDeny = "accounts-deny"
        case accountsViewOnly = "accounts-view-only"
        case revoked
        case coreFailed = "core-failed"
        case coreUnavailable = "core-unavailable"
        case callOutgoing = "call-outgoing"
        case callActive = "call-active"
        case callControls = "call-controls"
        case callHold = "call-hold"
        case callTwo = "call-two"
        case callIncoming = "call-incoming"
        case callWaiting = "call-waiting"
        case callUnencrypted = "call-unencrypted"
        case callDiagnostics = "call-diagnostics"
        case callConsult = "call-consult"
        case callBlind = "call-blind"
        case callEnded = "call-ended"
        case callFailed = "call-failed"

        var startFailure: CoreFailure? {
            self == .coreUnavailable ? .code(.unavailable) : nil
        }

        var coreLogRecords: [String] {
            switch self {
            case .coreFailed, .coreUnavailable:
                [
                    "2026-12-13T09:41:07.118204Z  INFO hail_ffi::core: the core is starting",
                    "2026-12-13T09:41:07.131877Z  WARN hail_core::secrets::open: the login keychain is not available backend=\"ephemeral\"",
                    "2026-12-13T09:41:07.294512Z ERROR hail_ffi::core: the core did not start error=the data directory cannot be opened: permission denied",
                ]
            default:
                []
            }
        }

        var initialState: WireState {
            var state = MockState.base()
            switch self {
            case .address:
                state.signIn.address = "ana.ribeiro@example.com"
            case .resolving:
                state.signIn.step = .resolving
                state.signIn.address = "ana.ribeiro@example.com"
                state.signIn.domain = "example.com"
                state.signIn.busy = true
            case .notFound:
                state.signIn.step = .failed
                state.signIn.failure = .notFound
                state.signIn.address = "example.com"
                state.signIn.domain = "example.com"
            case .untrusted:
                state.signIn.step = .failed
                state.signIn.failure = .tls
                state.signIn.address = "hail.example.com"
                state.signIn.domain = "hail.example.com"
            case .password:
                state.session.server = MockState.server(devMode: true)
                state.signIn = MockState.challenge(error: "Wrong username or password.")
            case .passwordHTTP:
                state.session.server = MockState.server(devMode: true)
                state.signIn = MockState.challenge(error: nil)
                state.signIn.address = "http://127.0.0.1:8080"
            case .passwordFields:
                state.session.server = MockState.server(devMode: false)
                state.signIn = MockState.challenge(
                    error: nil, fields: MockState.extraFields)
            case .error:
                state.session.server = MockState.server(devMode: false)
                state.signIn = MockState.methods(failure: .rejected)
            case .setup:
                state.session = MockState.session(kind: .signedIn, devMode: false)
                state.user = MockState.user
                state.accounts = MockState.accounts(registered: false)
                state.signIn.step = .provisioning
                state.signIn.domain = MockState.domain
            case .setupWaiting, .setupLive:
                state.session = MockState.session(kind: .signedIn, devMode: false)
                state.user = MockState.user
                state.signIn.step = .provisioning
                state.signIn.domain = MockState.domain
            case .setupHTTP:
                state.session = MockState.session(kind: .signedIn, devMode: true)
                state.user = MockState.user
                state.accounts = MockState.accounts(registered: false)
                state.signIn.step = .provisioning
                state.signIn.domain = MockState.domain
                state.signIn.address = "http://127.0.0.1:8080"
            case .main, .recents, .recentsPaged, .recentsEmpty, .directory:
                state = MockState.signedIn(devMode: false)
            case .mainNoName:
                state = MockState.signedIn(devMode: false)
                state.user = WireUser(name: "", email: MockState.user.email)
            case .mainNoIdentity:
                state = MockState.signedIn(devMode: false)
                state.user = WireUser(name: "", email: "")
            case .mainAvatars:
                state = MockState.signedIn(devMode: false)
                state.user = MockState.avatarUser
            case .mainDev:
                state = MockState.signedIn(devMode: true)
            case .mainEphemeral:
                state = MockState.signedIn(devMode: false)
                state.secretStore = WireSecretStore(backend: .ephemeral, reason: "no_keychain")
            case .coreFailed:
                state.core = CoreWire(status: .failed, dataDirReady: false)
            case .coreUnavailable:
                break
            case .mainConnecting:
                state = MockState.signedIn(devMode: false)
                state.accounts = state.accounts.map {
                    var account = $0
                    account.status = .registering
                    return account
                }
            case .keypad:
                state = KeypadMocks.initialState()
            case .settingsStandalone, .accountsDomains, .accountsDeny, .accountsViewOnly, .revoked:
                state = SettingsMocks.state(for: self)
            case .mainNoAccounts:
                state = MockState.signedIn(devMode: false)
                state.accounts = []
            case .callOutgoing, .callActive, .callControls, .callHold, .callTwo, .callIncoming,
                .callWaiting, .callUnencrypted, .callDiagnostics, .callConsult, .callBlind,
                .callEnded, .callFailed:
                state = CallMocks.state(for: self)
            }
            return state
        }
    }
#endif
