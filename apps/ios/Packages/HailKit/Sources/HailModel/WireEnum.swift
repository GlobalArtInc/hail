public protocol WireEnum: Codable, Hashable, Sendable {
    static var known: [String: Self] { get }
    static func unknown(_ value: String) -> Self
    var unknownValue: String? { get }
}

extension WireEnum {
    public init(wireValue: String) {
        self = Self.known[wireValue] ?? Self.unknown(wireValue)
    }

    public var wireValue: String {
        if let value = unknownValue {
            return value
        }
        for (name, candidate) in Self.known where candidate == self {
            return name
        }
        preconditionFailure("a case of \(Self.self) is missing from its table")
    }

    public init(from decoder: any Decoder) throws {
        let value = try decoder.singleValueContainer().decode(String.self)
        self.init(wireValue: value)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(wireValue)
    }
}
