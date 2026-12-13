#if DEBUG
    import Foundation
    import HailModel

    actor ScenarioBackend: CoreBackend {
        var state: WireState
        private var rev: UInt64 = 0
        private var live: AsyncStream<String>.Continuation?
        var pending: Task<Void, Never>?
        private let startFailure: CoreFailure?
        private var provisionsOnSubscribe: Bool
        private var lookup: LookupMocks

        init(
            initial: WireState, startFailure: CoreFailure? = nil, provisions: Bool = false,
            lookup: LookupMocks = LookupMocks(history: [])
        ) {
            self.lookup = lookup
            self.state = initial
            self.startFailure = startFailure
            self.provisionsOnSubscribe = provisions
        }

        func start() async throws(CoreFailure) {
            if let startFailure {
                throw startFailure
            }
        }

        func subscribe() async throws(CoreFailure) -> AsyncStream<String> {
            let (stream, continuation) = AsyncStream.makeStream(of: String.self)
            live?.finish()
            live = continuation
            rev += 1
            try send(.snapshot(rev: rev, state: state))
            if provisionsOnSubscribe {
                provisionsOnSubscribe = false
                schedule(after: 0.3) { backend in
                    backend.leaveProvisioning()
                }
            }
            return stream
        }

        func shutdown() async {
            pending?.cancel()
            live?.finish()
            live = nil
        }

        func execute(_ request: Request) async throws(CoreFailure) -> JSONValue {
            switch request {
            case .signinDiscover(let address):
                try discover(address)
            case .signinChooseMethod:
                try requireSignedOut()
                try publish(.signIn(MockState.challenge(error: nil)))
            case .signinAnswer(_, let values):
                try requireSignedOut()
                try answer(values)
            case .signinBack, .signinCancel, .signinRestart:
                try requireSignedOut()
                try reset()
            case .signinSkip:
                try requireSignedOut()
                try publish(
                    .session(
                        WireSession(
                            kind: .personalOnly, revoked: false, server: nil, reachable: true)))
            case .sessionSignOut:
                try signOut()
            case .callSetDnd, .manualCreate, .manualUpdate, .manualDelete, .sessionAckRevoked:
                return try settingsExecute(request)
            case .historyPage, .historyDelete, .historyClear, .historyMarkSeen, .directorySearch:
                return try lookup.handle(request)
            default:
                return try executeCall(request)
            }
            return .null
        }

        private func requireSignedOut() throws(CoreFailure) {
            guard state.session.kind != .signedIn else {
                throw CoreFailure.code(.refused)
            }
        }

        private func send(_ message: Message) throws(CoreFailure) {
            do {
                live?.yield(try message.jsonString())
            } catch {
                throw CoreFailure.invalidResponse
            }
        }

        func publish(_ slice: WireSlice) throws(CoreFailure) {
            slice.apply(to: &state)
            rev += 1
            try send(.slice(rev: rev, slice: slice))
        }

        func schedule(
            after seconds: Double,
            _ step: @escaping @Sendable (isolated ScenarioBackend) async -> Void
        ) {
            pending?.cancel()
            pending = Task { [self] in
                do {
                    try await Task.sleep(for: .seconds(seconds))
                } catch {
                    return
                }
                await step(self)
            }
        }

        private func reset() throws(CoreFailure) {
            pending?.cancel()
            if state.session.kind == .noSession {
                try publish(
                    .session(
                        WireSession(kind: .noSession, revoked: false, server: nil, reachable: true)
                    ))
            }
            var signIn = state.signIn
            signIn.step = .address
            signIn.failure = nil
            signIn.challenge = nil
            signIn.busy = false
            try publish(.signIn(signIn))
        }

        private func discover(_ address: String) throws(CoreFailure) {
            try requireSignedOut()
            guard !state.signIn.busy else {
                throw CoreFailure.code(.busy)
            }
            let text = address.trimmingCharacters(in: .whitespaces)
            let host = text.split(separator: "@").last.map(String.init) ?? text
            var signIn = MockState.base().signIn
            signIn.step = .resolving
            signIn.address = text
            signIn.domain = host
            signIn.busy = true
            try publish(.signIn(signIn))
            schedule(after: 1.2) { backend in
                backend.finishDiscovery(address: text, host: host)
            }
        }

        private func finishDiscovery(address: String, host: String) {
            var signIn = MockState.base().signIn
            signIn.address = address
            signIn.domain = host
            do {
                if host == "example.com" || host.contains("notfound") {
                    signIn.step = .failed
                    signIn.failure = .notFound
                } else if host.contains("untrusted") || host.contains("tls") {
                    signIn.step = .failed
                    signIn.failure = .tls
                } else if host.contains("offline") {
                    signIn.step = .failed
                    signIn.failure = .offline
                } else {
                    let dev = host.contains("dev")
                    try publish(
                        .session(
                            WireSession(
                                kind: .noSession, revoked: false,
                                server: MockState.server(devMode: dev),
                                reachable: true)))
                    signIn = MockState.methods(failure: nil)
                    signIn.address = address
                }
                try publish(.signIn(signIn))
            } catch {
                return
            }
        }

        private func answer(_ values: [String: SecretText]) throws(CoreFailure) {
            let password: String
            do {
                let data = try JSONEncoder().encode(values)
                let decoded = try JSONDecoder().decode([String: String].self, from: data)
                password = decoded["password"] ?? ""
            } catch {
                throw CoreFailure.code(.invalidArgument)
            }
            if password == "wrong" {
                try publish(.signIn(MockState.challenge(error: "Wrong username or password.")))
                return
            }
            let devMode = state.session.server?.devMode ?? false
            try publish(.session(MockState.session(kind: .signedIn, devMode: devMode)))
            try publish(.user(MockState.user))
            var signIn = state.signIn
            signIn.step = .provisioning
            signIn.challenge = nil
            try publish(.signIn(signIn))
            schedule(after: 0.3) { backend in
                backend.leaveProvisioning()
            }
        }

        private func leaveProvisioning() {
            do {
                var signIn = state.signIn
                signIn.step = .address
                try publish(.signIn(signIn))
            } catch {
                return
            }
            schedule(after: 1.5) { backend in
                backend.deliverAccounts()
            }
        }

        private func deliverAccounts() {
            do {
                try publish(.accounts(MockState.accounts(registered: false)))
            } catch {
                return
            }
            schedule(after: 2) { backend in
                backend.registerAccounts()
            }
        }

        private func registerAccounts() {
            do {
                try publish(.accounts(MockState.accounts(registered: true)))
            } catch {
                return
            }
        }

        private func signOut() throws(CoreFailure) {
            pending?.cancel()
            try publish(
                .session(
                    WireSession(kind: .personalOnly, revoked: false, server: nil, reachable: true)))
            try publish(.user(nil))
            try publish(.accounts([]))
            try publish(.signIn(MockState.base().signIn))
        }
    }
#endif
