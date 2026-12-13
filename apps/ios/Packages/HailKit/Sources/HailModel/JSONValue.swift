import Foundation

public enum JSONValue: Hashable, Sendable {
    case null
    case bool(Bool)
    case number(Double)
    case integer(Int64)
    case unsigned(UInt64)
    case string(String)
    case array([JSONValue])
    case object([String: JSONValue])

    private static let exactDoubleLimit: Double = 9_007_199_254_740_992

    public static func int(_ value: Int) -> JSONValue {
        guard Double(value.magnitude) >= exactDoubleLimit else {
            return .number(Double(value))
        }
        return .integer(Int64(value))
    }

    public var objectValue: [String: JSONValue]? {
        if case .object(let value) = self {
            return value
        }
        return nil
    }

    public var stringValue: String? {
        if case .string(let value) = self {
            return value
        }
        return nil
    }

    public func strippingNulls() -> JSONValue {
        switch self {
        case .object(let members):
            return .object(
                members.filter { $0.value != .null }.mapValues { $0.strippingNulls() })
        case .array(let items):
            return .array(items.map { $0.strippingNulls() })
        default:
            return self
        }
    }
}

extension JSONValue: Codable {
    public init(from decoder: any Decoder) throws {
        let container = try decoder.singleValueContainer()
        if container.decodeNil() {
            self = .null
        } else if let value = try? container.decode(Bool.self) {
            self = .bool(value)
        } else if let value = try? container.decode(Double.self) {
            self = Self.exact(value, in: container)
        } else if let value = try? container.decode(String.self) {
            self = .string(value)
        } else if let value = try? container.decode([JSONValue].self) {
            self = .array(value)
        } else {
            self = .object(try container.decode([String: JSONValue].self))
        }
    }

    private static func exact(
        _ value: Double,
        in container: any SingleValueDecodingContainer
    ) -> JSONValue {
        guard value.magnitude >= exactDoubleLimit, value.rounded() == value else {
            return .number(value)
        }
        if let integer = try? container.decode(Int64.self) {
            return .integer(integer)
        }
        if let unsigned = try? container.decode(UInt64.self) {
            return .unsigned(unsigned)
        }
        return .number(value)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .null: try container.encodeNil()
        case .bool(let value): try container.encode(value)
        case .number(let value): try container.encode(value)
        case .integer(let value): try container.encode(value)
        case .unsigned(let value): try container.encode(value)
        case .string(let value): try container.encode(value)
        case .array(let value): try container.encode(value)
        case .object(let value): try container.encode(value)
        }
    }
}

extension JSONValue {
    public init(parsing text: String) throws {
        self = try JSONDecoder().decode(JSONValue.self, from: Data(text.utf8))
    }

    public func decoded<Value: Decodable>(as type: Value.Type) throws -> Value {
        let data = try JSONEncoder().encode(self)
        return try JSONDecoder().decode(type, from: data)
    }

    public init(encoding value: some Encodable) throws {
        let data = try JSONEncoder().encode(value)
        self = try JSONDecoder().decode(JSONValue.self, from: data)
    }
}
