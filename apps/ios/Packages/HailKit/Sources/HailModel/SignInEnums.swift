public enum WireSignInStep: WireEnum {
    case address
    case resolving
    case methods
    case challenge
    case browser
    case provisioning
    case failed
    case unknown(String)

    public static let known: [String: WireSignInStep] = [
        "address": .address,
        "resolving": .resolving,
        "methods": .methods,
        "challenge": .challenge,
        "browser": .browser,
        "provisioning": .provisioning,
        "failed": .failed,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireMethodKind: WireEnum {
    case challenge
    case browser
    case unsupported
    case unknown(String)

    public static let known: [String: WireMethodKind] = [
        "challenge": .challenge,
        "browser": .browser,
        "unsupported": .unsupported,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireFieldKind: WireEnum {
    case text
    case secret
    case otp
    case choice
    case unknown(String)

    public static let known: [String: WireFieldKind] = [
        "text": .text,
        "secret": .secret,
        "otp": .otp,
        "choice": .choice,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireSignInFailure: WireEnum {
    case notFound
    case tls
    case offline
    case needsUpdate
    case unavailable
    case rejected
    case timedOut
    case unknown(String)

    public static let known: [String: WireSignInFailure] = [
        "not_found": .notFound,
        "tls": .tls,
        "offline": .offline,
        "needs_update": .needsUpdate,
        "unavailable": .unavailable,
        "rejected": .rejected,
        "timed_out": .timedOut,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}
