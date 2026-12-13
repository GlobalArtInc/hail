public enum WireLifecyclePhase: WireEnum {
    case foreground
    case background
    case unknown(String)

    public static let known: [String: WireLifecyclePhase] = [
        "foreground": .foreground,
        "background": .background,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}
