import Testing

@testable import HailModel

struct SetupGateTests {
    private func account(_ status: WireAccountStatus, kind: WireAccountKind = .provisioned)
        -> WireAccount
    {
        WireAccount(
            id: "a\(status.wireValue)", kind: kind, label: "Line", address: "1@pbx",
            authUser: nil, locked: true, status: status, manual: nil)
    }

    private func state(
        _ kind: WireSessionKind, step: WireSignInStep = .address,
        accounts: [WireAccountStatus] = [],
        personal: [WireAccountStatus] = []
    ) -> WireState {
        WireState(
            core: CoreWire(status: .running, dataDirReady: true),
            secretStore: WireSecretStore(backend: .dataProtectionKeychain, reason: nil),
            session: WireSession(kind: kind, revoked: false, server: nil, reachable: true),
            user: nil,
            signIn: WireSignIn(
                step: step, address: "", domain: nil, organisation: nil, methods: [],
                challenge: nil, failure: nil, requiredVersion: nil, busy: false),
            accounts: personal.map { account($0, kind: .manual) } + accounts.map { account($0) },
            manualPolicy: .allow, calls: [], lastCallFailure: nil, doNotDisturb: false,
            audio: WireAudio(
                available: true, inputs: [], outputs: [],
                capture: WireRole(choice: "default", active: nil),
                playback: WireRole(choice: "default", active: nil),
                ring: WireRole(choice: "default", active: nil)),
            diagnostics: WireDiagnostics(trace: WireTrace(on: false, expiresAtMs: nil), stats: [:]),
            history: WireHistory(rev: 0, seenUntilMs: 0))
    }

    private func gate(after states: WireState...) -> SetupGate {
        var gate = SetupGate()
        for state in states {
            gate.observe(state)
        }
        return gate
    }

    @Test func aRestoredSessionGoesStraightToMain() {
        #expect(!gate(after: state(.signedIn, accounts: [.registering])).isActive)
    }

    @Test func setupStaysWhenProvisioningLeavesBeforeTheAccountsArrive() {
        let gate = gate(
            after: state(.noSession), state(.signedIn, step: .provisioning),
            state(.signedIn))
        #expect(gate.isActive)
    }

    @Test func setupWaitsForEveryAccountToLeaveRegistering() {
        var gate = gate(
            after: state(.noSession), state(.signedIn, step: .provisioning), state(.signedIn))
        gate.observe(state(.signedIn, accounts: [.registered, .registering]))
        #expect(gate.isActive)
        gate.observe(state(.signedIn, accounts: [.registered, .failed]))
        #expect(!gate.isActive)
    }

    @Test func setupStartsFromTheSessionEvenIfTheProvisioningStepWasMissed() {
        #expect(gate(after: state(.noSession), state(.signedIn)).isActive)
        #expect(
            gate(after: state(.personalOnly), state(.signedIn, accounts: [.registering])).isActive)
    }

    @Test func personalAccountsDoNotCountAsTheProvisionedOnes() {
        var gate = gate(
            after: state(.personalOnly, personal: [.registered]),
            state(.signedIn, step: .provisioning, personal: [.registered]),
            state(.signedIn, personal: [.registered]))
        #expect(gate.isActive)
        gate.observe(state(.signedIn, accounts: [.registered], personal: [.registering]))
        #expect(!gate.isActive)
    }

    @Test func accountsDoNotEndSetupWhileProvisioningStillRuns() {
        let gate = gate(
            after: state(.noSession), state(.signedIn, step: .provisioning, accounts: [.registered])
        )
        #expect(gate.isActive)
    }

    @Test func continueEndsSetupForGoodAndOnlyAfterItWasOffered() {
        var gate = gate(after: state(.noSession), state(.signedIn, step: .provisioning))
        #expect(!gate.continueAvailable)
        gate.allowContinue()
        #expect(gate.continueAvailable)
        gate.continueTapped()
        #expect(!gate.isActive)
        gate.observe(state(.signedIn, step: .provisioning))
        gate.observe(state(.signedIn, accounts: [.registering]))
        #expect(!gate.isActive)
    }

    @Test func signingOutRearmsTheGate() {
        var gate = gate(
            after: state(.noSession), state(.signedIn, accounts: [.registered]))
        #expect(!gate.isActive)
        gate.observe(state(.personalOnly))
        gate.observe(state(.signedIn, step: .provisioning))
        #expect(gate.isActive)
    }

    @Test func previewDoesNotChangeTheGate() {
        let gate = gate(after: state(.noSession))
        let preview = gate.observing(state(.signedIn))
        #expect(preview.isActive)
        #expect(!gate.isActive)
    }
}
