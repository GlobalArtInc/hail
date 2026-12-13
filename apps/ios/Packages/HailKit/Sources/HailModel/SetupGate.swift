public struct SetupGate: Equatable, Sendable {
    public private(set) var isActive = false
    public private(set) var continueAvailable = false
    private var previousKind: WireSessionKind?
    private var finished = false

    public init() {}

    public func observing(_ state: WireState) -> SetupGate {
        var next = self
        next.observe(state)
        return next
    }

    public mutating func observe(_ state: WireState) {
        let kind = state.session.kind
        defer { previousKind = kind }
        guard kind == .signedIn else {
            isActive = false
            continueAvailable = false
            finished = false
            return
        }
        if !isActive && !finished {
            let justSignedIn = previousKind.map { $0 != .signedIn } ?? false
            if justSignedIn || state.signIn.step == .provisioning {
                isActive = true
            }
        }
        if isActive && Self.isSettled(state) {
            finish()
        }
    }

    public mutating func allowContinue() {
        if isActive {
            continueAvailable = true
        }
    }

    public mutating func continueTapped() {
        if isActive {
            finish()
        }
    }

    private mutating func finish() {
        isActive = false
        continueAvailable = false
        finished = true
    }

    private static func isSettled(_ state: WireState) -> Bool {
        let provisioned = state.accounts.filter { $0.kind == .provisioned }
        return state.signIn.step != .provisioning
            && !provisioned.isEmpty
            && provisioned.allSatisfy { $0.status != .registering }
    }
}
