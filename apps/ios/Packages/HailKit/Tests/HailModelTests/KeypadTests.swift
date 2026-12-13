import Testing

@testable import HailModel

struct KeypadTests {
    private func account(_ id: String, _ status: WireAccountStatus) -> WireAccount {
        WireAccount(
            id: id, kind: .provisioned, label: id, address: "\(id)@pbx.example.com",
            authUser: nil, locked: true, status: status, manual: nil)
    }

    private func state(
        accounts: [WireAccount] = [],
        kind: WireSessionKind = .signedIn,
        reachable: Bool = true,
        dnd: Bool = false
    ) -> WireState {
        WireState(
            core: CoreWire(status: .running, dataDirReady: true),
            secretStore: WireSecretStore(backend: .dataProtectionKeychain, reason: nil),
            session: WireSession(
                kind: kind, revoked: false,
                server: WireServer(
                    domain: "hail.example.com", name: "Example Corp", devMode: false),
                reachable: reachable),
            user: nil,
            signIn: WireSignIn(
                step: .address, address: "", domain: nil, organisation: nil, methods: [],
                challenge: nil, failure: nil, requiredVersion: nil, busy: false),
            accounts: accounts, manualPolicy: .allow, calls: [], lastCallFailure: nil,
            doNotDisturb: dnd,
            audio: WireAudio(
                available: true, inputs: [], outputs: [],
                capture: WireRole(choice: "default", active: nil),
                playback: WireRole(choice: "default", active: nil),
                ring: WireRole(choice: "default", active: nil)),
            diagnostics: WireDiagnostics(trace: WireTrace(on: false, expiresAtMs: nil), stats: [:]),
            history: WireHistory(rev: 0, seenUntilMs: 0))
    }

    private func entry(
        _ id: String, _ peer: String, name: String? = nil, kind: WireHistoryKind = .answered
    ) -> WireHistoryEntry {
        WireHistoryEntry(
            id: id, kind: kind, peer: peer, displayName: name, accountId: "a",
            startedAtMs: 1_000, durationMs: 0, connected: true, reason: "", sipStatus: nil)
    }

    private func person(_ id: String, _ name: String, _ numbers: [String]) -> WireDirectoryEntry {
        WireDirectoryEntry(
            id: id, name: name, extensions: numbers, email: nil, department: "Sales",
            source: "directory")
    }

    @Test func inputStopsAtTheLimitAndDeletesOneSymbol() {
        var input = KeypadInput()
        input.replace(with: String(repeating: "1", count: KeypadInput.maxLength))
        #expect(input.digits.count == KeypadInput.maxLength)
        input.append("2")
        #expect(input.digits.count == KeypadInput.maxLength)
        input.deleteLast()
        #expect(input.digits.count == KeypadInput.maxLength - 1)
    }

    @Test func inputFollowsTheCoreDialRule() {
        var input = KeypadInput()
        input.append("1")
        input.append("+")
        #expect(input.digits == "1")
        input.clear()
        input.append("+")
        input.append("*")
        input.append("#")
        input.append("+")
        input.append("4")
        #expect(input.digits == "+4")
        input.clear()
        input.append("*")
        input.append("7")
        input.append("#")
        #expect(input.digits == "*7#")
        input.replace(with: String(repeating: "1", count: KeypadInput.maxLength + 1))
        #expect(input.digits == "*7#")
        input.replace(with: "+1*")
        #expect(input.digits == "*7#")
    }

    @Test func dialTargetRuleMatchesTheCore() {
        #expect(DialTarget.accepts("*72#"))
        #expect(DialTarget.accepts(""))
        #expect(DialTarget.accepts("+"))
        #expect(DialTarget.accepts("+442079460958"))
        #expect(DialTarget.accepts(String(repeating: "1", count: 32)))
        #expect(DialTarget.accepts("+" + String(repeating: "1", count: 32)))
        #expect(!DialTarget.accepts(String(repeating: "1", count: 33)))
        #expect(!DialTarget.accepts("+" + String(repeating: "1", count: 33)))
        #expect(!DialTarget.accepts("12+3"))
        #expect(!DialTarget.accepts("++1"))
        #expect(!DialTarget.accepts("+1#"))
        #expect(!DialTarget.accepts("+*1"))
        #expect(!DialTarget.accepts("12ab"))
        #expect(!DialTarget.accepts("1 2"))
    }

    @Test func theCoreDropsSeparatorsAndKnowsFourSchemes() {
        #expect(DialTarget.acceptedByCore("  +1 555 0142 "))
        #expect(DialTarget.acceptedByCore("+44 (20) 7946-0958"))
        #expect(DialTarget.acceptedByCore("*72#"))
        #expect(DialTarget.acceptedByCore("SIP:alice@host.example"))
        #expect(DialTarget.acceptedByCore("sips:alice@host.example"))
        #expect(DialTarget.acceptedByCore("tel:+15550142"))
        #expect(DialTarget.acceptedByCore("callto:alice"))
        #expect(!DialTarget.acceptedByCore(""))
        #expect(!DialTarget.acceptedByCore("   "))
        #expect(!DialTarget.acceptedByCore("+"))
        #expect(!DialTarget.acceptedByCore("(+1) 555"))
        #expect(!DialTarget.acceptedByCore("12+3"))
        #expect(!DialTarget.acceptedByCore("+1#"))
        #expect(!DialTarget.acceptedByCore("alice@host.example"))
        #expect(!DialTarget.acceptedByCore(String(repeating: "1", count: 33)))
    }

    @Test func aRefusedAlternateSymbolTypesTheDigitInstead() {
        var input = KeypadInput()
        input.replace(with: "10")
        input.appendAlternate("+", fallback: "0")
        input.append("1")
        #expect(input.digits == "1001")
        input.clear()
        input.appendAlternate("+", fallback: "0")
        #expect(input.digits == "+")
    }

    @Test func readinessFollowsTheChosenAccount() {
        var input = KeypadInput()
        #expect(CallReadiness(input: input, account: account("a", .registered)) == .noNumber)
        input.append("2")
        #expect(CallReadiness(input: input, account: account("a", .registered)).canCall)
        #expect(
            CallReadiness(input: input, account: account("a", .registering))
                == .accountRegistering("a"))
        #expect(CallReadiness(input: input, account: account("a", .waitingNetwork)) == .offline)
        #expect(CallReadiness(input: input, account: account("a", .failed)) == .accountUnavailable)
        #expect(CallReadiness(input: input, account: nil) == .noAccount)
    }

    @Test func lineTitleUsesTheExtensionOrTheWholeAddress() {
        func titled(_ label: String, _ address: String) -> String {
            WireAccount(
                id: "a", kind: .manual, label: label, address: address, authUser: nil,
                locked: false, status: .registered, manual: nil
            ).keypadTitle
        }
        #expect(titled("Sales line", "2001@pbx.example.com") == "Sales line · 2001")
        #expect(titled("Personal", "ana@sip.example.org") == "Personal · ana@sip.example.org")
        #expect(titled("Personal", "sips:ana@sip.example.org") == "Personal · ana@sip.example.org")
        #expect(titled("", "2001@pbx.example.com") == "2001")
    }

    @Test func summaryPutsUpdateBeforeEverything() {
        let accounts = [account("a", .registered)]
        #expect(AccountsSummary(accounts: accounts).kind == .registered(1))
        #expect(AccountsSummary(accounts: accounts, updateRequired: true).kind == .updateRequired)
        #expect(AccountsSummary(accounts: [account("a", .waitingNetwork)]).kind == .offline)
    }

    @Test func tallScreensKeepFullKeysAndShortScreensShrinkThem() {
        let tall = KeypadMetrics(availableHeight: 669)
        #expect(tall.keySide == 72)
        #expect(tall.regionHeight == 132)
        let short = KeypadMetrics(availableHeight: 553)
        #expect(short.keySide < 72)
        #expect(short.regionHeight >= KeypadMetrics.minimumRegionHeight)
        let tiny = KeypadMetrics(availableHeight: 300)
        #expect(tiny.keySide == KeypadMetrics.shortestKeySide)
        #expect(tiny.regionHeight == KeypadMetrics.fallbackRegionHeight)
    }

    @Test func suggestionsListDirectoryPrefixMatchesBeforeHistory() {
        let rows = KeypadSuggestions.build(
            digits: "20",
            directory: [
                person("1", "Sales queue", ["2000"]), person("2", "Marcus Chen", ["3012"]),
                person("3", "Priya Nair", ["2002"]),
            ],
            history: [entry("9", "2002", name: "Priya Nair")])
        #expect(rows.map(\.target) == ["2000", "2002"])
        #expect(rows.map(\.initials) == ["SQ", "PN"])
    }

    @Test func suggestionsShowRecentsWhenNothingIsTypedWithoutRepeats() {
        let rows = KeypadSuggestions.build(
            digits: "", directory: [person("1", "Sales queue", ["2000"])],
            history: [
                entry("1", "3012", name: "Marcus Chen"), entry("2", "3012", name: "Marcus Chen"),
                entry("3", "+1 555 0142", kind: .missed), entry("4", "2000"),
            ])
        #expect(rows.map(\.target) == ["3012", "+1 555 0142"])
        #expect(rows.map(\.initials) == ["MC", "#"])
        #expect(rows[1].title == "+1 555 0142")
    }

    @Test func bannerPriorityAndTriggers() {
        let registered = [account("a", .registered)]
        #expect(
            KeypadBanner.current(state: state(accounts: registered), microphone: .granted) == nil)
        #expect(
            KeypadBanner.current(
                state: state(accounts: registered, dnd: true), microphone: .granted)
                == .doNotDisturb)
        #expect(
            KeypadBanner.current(state: state(accounts: registered, dnd: true), microphone: .denied)
                == .microphoneDenied)
        #expect(
            KeypadBanner.current(
                state: state(accounts: registered, reachable: false), microphone: .denied)
                == .unreachable(host: "hail.example.com"))
        #expect(
            KeypadBanner.current(
                state: state(accounts: [account("a", .waitingNetwork)], reachable: false),
                microphone: .denied) == .offline)
        #expect(
            KeypadBanner.current(
                state: state(accounts: registered, kind: .personalOnly, reachable: false),
                microphone: .undetermined) == nil)
    }

    @Test func updateBannerNeedsASessionAndAVersion() {
        var update = state(accounts: [account("a", .registered)])
        update.signIn.failure = .needsUpdate
        update.signIn.requiredVersion = "1.2.0"
        #expect(
            KeypadBanner.current(state: update, microphone: .granted)
                == .updateRequired(organisation: "Example Corp", version: "1.2.0"))
        update.signIn.requiredVersion = nil
        #expect(KeypadBanner.current(state: update, microphone: .granted) == nil)
        update.signIn.requiredVersion = "1.2.0"
        update.session.kind = .noSession
        #expect(KeypadBanner.current(state: update, microphone: .granted) == nil)
    }

    @Test func microphoneFlowAsksOnlyWhenUndetermined() {
        #expect(MicrophoneFlow(access: .granted).step == .finished)
        #expect(MicrophoneFlow(access: .denied).step == .finished)
        var flow = MicrophoneFlow(access: .undetermined)
        #expect(flow.step == .prompt)
        flow.answered(.denied)
        #expect(flow.step == .denied)
        flow.continued()
        #expect(flow.step == .finished)
        var granted = MicrophoneFlow(access: .undetermined)
        granted.answered(.granted)
        #expect(granted.step == .finished)
    }

    @Test func grantingInSettingsFinishesTheDeniedStep() {
        var flow = MicrophoneFlow(step: .denied)
        flow.accessChanged(.denied)
        #expect(flow.step == .denied)
        flow.accessChanged(.granted)
        #expect(flow.step == .finished)
    }
}
