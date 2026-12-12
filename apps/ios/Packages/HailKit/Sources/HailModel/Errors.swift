public enum ErrorCode: WireEnum {
    case failed
    case stopping
    case invalidArgument
    case forbidden
    case busy
    case notFound
    case refused
    case notSignedIn
    case unavailable
    case alreadyExists
    case cancelled
    case unknown(String)

    public static let known: [String: ErrorCode] = [
        "failed": .failed,
        "stopping": .stopping,
        "invalid_argument": .invalidArgument,
        "forbidden": .forbidden,
        "busy": .busy,
        "not_found": .notFound,
        "refused": .refused,
        "not_signed_in": .notSignedIn,
        "unavailable": .unavailable,
        "already_exists": .alreadyExists,
        "cancelled": .cancelled,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum CoreFailure: Error, Equatable, Hashable, Sendable {
    case code(ErrorCode)
    case invalidResponse
    case streamEnded
}
