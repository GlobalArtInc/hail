public enum CoreStatus: WireEnum {
    case stopped
    case starting
    case running
    case failed
    case unknown(String)

    public static let known: [String: CoreStatus] = [
        "stopped": .stopped,
        "starting": .starting,
        "running": .running,
        "failed": .failed,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum SecretBackend: WireEnum {
    case dataProtectionKeychain
    case secretService
    case loginKeychain
    case memory
    case ephemeral
    case unknown(String)

    public static let known: [String: SecretBackend] = [
        "data_protection_keychain": .dataProtectionKeychain,
        "secret_service": .secretService,
        "login_keychain": .loginKeychain,
        "memory": .memory,
        "ephemeral": .ephemeral,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireSessionKind: WireEnum {
    case noSession
    case signedIn
    case personalOnly
    case unknown(String)

    public static let known: [String: WireSessionKind] = [
        "none": .noSession,
        "signed_in": .signedIn,
        "personal_only": .personalOnly,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireAccountKind: WireEnum {
    case provisioned
    case manual
    case unknown(String)

    public static let known: [String: WireAccountKind] = [
        "provisioned": .provisioned,
        "manual": .manual,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireAccountStatus: WireEnum {
    case registered
    case registering
    case failed
    case waitingNetwork
    case offByPolicy
    case unknown(String)

    public static let known: [String: WireAccountStatus] = [
        "registered": .registered,
        "registering": .registering,
        "failed": .failed,
        "waiting_network": .waitingNetwork,
        "off_by_policy": .offByPolicy,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireRegistrationReason: WireEnum {
    case credentials
    case forbidden
    case limit
    case notFound
    case tls
    case server
    case other
    case unknown(String)

    public static let known: [String: WireRegistrationReason] = [
        "credentials": .credentials,
        "forbidden": .forbidden,
        "limit": .limit,
        "not_found": .notFound,
        "tls": .tls,
        "server": .server,
        "other": .other,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireTransport: WireEnum {
    case auto
    case udp
    case tcp
    case tls
    case unknown(String)

    public static let known: [String: WireTransport] = [
        "auto": .auto,
        "udp": .udp,
        "tcp": .tcp,
        "tls": .tls,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireSrtp: WireEnum {
    case off
    case optional
    case required
    case unknown(String)

    public static let known: [String: WireSrtp] = [
        "off": .off,
        "optional": .optional,
        "required": .required,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireManualPolicy: WireEnum {
    case allow
    case deny
    case allowDomains
    case viewOnly
    case unknown(String)

    public static let known: [String: WireManualPolicy] = [
        "allow": .allow,
        "deny": .deny,
        "allow_domains": .allowDomains,
        "view_only": .viewOnly,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireMediaPath: WireEnum {
    case direct
    case relayed
    case unknown(String)

    public static let known: [String: WireMediaPath] = [
        "direct": .direct,
        "relayed": .relayed,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireSignalling: WireEnum {
    case tls
    case unencrypted
    case unknown(String)

    public static let known: [String: WireSignalling] = [
        "tls": .tls,
        "unencrypted": .unencrypted,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireMediaEncryption: WireEnum {
    case unencrypted
    case sdesSrtp
    case dtlsSrtp
    case unknown(String)

    public static let known: [String: WireMediaEncryption] = [
        "none": .unencrypted,
        "sdes_srtp": .sdesSrtp,
        "dtls_srtp": .dtlsSrtp,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}
