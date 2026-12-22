import HailModel

enum RegistrationFailureText {
    static func bodyKey(_ failure: WireRegistrationFailure) -> String {
        "ios.accounts.failure.\(suffix(failure.reason))"
    }

    static func labelKey(_ failure: WireRegistrationFailure) -> String {
        "ios.keypad.failure.\(suffix(failure.reason))"
    }

    private static func suffix(_ reason: WireRegistrationReason) -> String {
        switch reason {
        case .credentials: "credentials"
        case .forbidden: "forbidden"
        case .limit: "limit"
        case .notFound: "not_found"
        case .tls: "tls"
        case .server: "server"
        case .other, .unknown: "other"
        }
    }
}
