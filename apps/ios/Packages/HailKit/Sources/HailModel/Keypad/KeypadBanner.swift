public enum KeypadBanner: Equatable, Sendable {
    case offline
    case updateRequired(organisation: String, version: String)
    case unreachable(host: String?)
    case microphoneDenied
    case doNotDisturb

    public static func current(state: WireState, microphone: MicrophoneAccess) -> KeypadBanner? {
        if let update = updateRequired(state) {
            return update
        }
        if AccountsSummary(accounts: state.accounts).kind == .offline {
            return .offline
        }
        if state.session.kind == .signedIn && !state.session.reachable {
            return .unreachable(host: state.session.server?.domain)
        }
        if microphone == .denied {
            return .microphoneDenied
        }
        if state.doNotDisturb {
            return .doNotDisturb
        }
        return nil
    }

    public static func updateRequired(_ state: WireState) -> KeypadBanner? {
        guard state.session.kind != .noSession, state.signIn.failure == .needsUpdate,
            let version = state.signIn.requiredVersion, !version.isEmpty
        else {
            return nil
        }
        let organisation =
            [state.session.server?.name, state.signIn.organisation, state.signIn.domain]
            .compactMap { $0 }
            .first(where: { !$0.isEmpty }) ?? ""
        return .updateRequired(organisation: organisation, version: version)
    }

    public var regionHeight: Double {
        switch self {
        case .microphoneDenied: 148
        case .updateRequired: 140
        default: KeypadMetrics.regionHeight
        }
    }
}
