import Foundation

public struct WireNotice: Hashable, Sendable {
    public var kind: NoticeKind
    public var details: [String: JSONValue]

    public init(kind: NoticeKind, details: [String: JSONValue] = [:]) {
        self.kind = kind
        self.details = details
    }
}

extension WireNotice: Codable {
    public init(from decoder: any Decoder) throws {
        var members = try [String: JSONValue](from: decoder)
        guard let kind = members.removeValue(forKey: "kind")?.stringValue else {
            throw DecodingError.dataCorrupted(
                .init(codingPath: decoder.codingPath, debugDescription: "a notice has no kind"))
        }
        self.init(kind: NoticeKind(wireValue: kind), details: members)
    }

    public func encode(to encoder: any Encoder) throws {
        var members = details
        members["kind"] = .string(kind.wireValue)
        try members.encode(to: encoder)
    }
}

public enum WireSlice: Equatable, Sendable {
    case core(CoreWire)
    case secretStore(WireSecretStore)
    case session(WireSession)
    case user(WireUser?)
    case signIn(WireSignIn)
    case accounts([WireAccount])
    case manualPolicy(WireManualPolicy)
    case calls([WireCall])
    case lastCallFailure(WireCallFailure?)
    case doNotDisturb(Bool)
    case audio(WireAudio)
    case diagnostics(WireDiagnostics)
    case history(WireHistory)
    case unknown(String)

    public func apply(to state: inout WireState) {
        switch self {
        case .core(let value): state.core = value
        case .secretStore(let value): state.secretStore = value
        case .session(let value): state.session = value
        case .user(let value): state.user = value
        case .signIn(let value): state.signIn = value
        case .accounts(let value): state.accounts = value
        case .manualPolicy(let value): state.manualPolicy = value
        case .calls(let value): state.calls = value
        case .lastCallFailure(let value): state.lastCallFailure = value
        case .doNotDisturb(let value): state.doNotDisturb = value
        case .audio(let value): state.audio = value
        case .diagnostics(let value): state.diagnostics = value
        case .history(let value): state.history = value
        case .unknown: break
        }
    }
}

extension WireSlice: Codable {
    private enum CodingKeys: String, CodingKey {
        case slice
        case value
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let name = try container.decode(String.self, forKey: .slice)
        switch name {
        case "core": self = .core(try container.decode(CoreWire.self, forKey: .value))
        case "secretStore":
            self = .secretStore(try container.decode(WireSecretStore.self, forKey: .value))
        case "session": self = .session(try container.decode(WireSession.self, forKey: .value))
        case "user": self = .user(try container.decodeIfPresent(WireUser.self, forKey: .value))
        case "signIn": self = .signIn(try container.decode(WireSignIn.self, forKey: .value))
        case "accounts":
            self = .accounts(try container.decode([WireAccount].self, forKey: .value))
        case "manualPolicy":
            self = .manualPolicy(try container.decode(WireManualPolicy.self, forKey: .value))
        case "calls": self = .calls(try container.decode([WireCall].self, forKey: .value))
        case "lastCallFailure":
            self = .lastCallFailure(
                try container.decodeIfPresent(WireCallFailure.self, forKey: .value))
        case "doNotDisturb":
            self = .doNotDisturb(try container.decode(Bool.self, forKey: .value))
        case "audio": self = .audio(try container.decode(WireAudio.self, forKey: .value))
        case "diagnostics":
            self = .diagnostics(try container.decode(WireDiagnostics.self, forKey: .value))
        case "history": self = .history(try container.decode(WireHistory.self, forKey: .value))
        default: self = .unknown(name)
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .core(let value): try put("core", value, in: &container)
        case .secretStore(let value): try put("secretStore", value, in: &container)
        case .session(let value): try put("session", value, in: &container)
        case .user(let value): try put("user", value, in: &container)
        case .signIn(let value): try put("signIn", value, in: &container)
        case .accounts(let value): try put("accounts", value, in: &container)
        case .manualPolicy(let value): try put("manualPolicy", value, in: &container)
        case .calls(let value): try put("calls", value, in: &container)
        case .lastCallFailure(let value): try put("lastCallFailure", value, in: &container)
        case .doNotDisturb(let value): try put("doNotDisturb", value, in: &container)
        case .audio(let value): try put("audio", value, in: &container)
        case .diagnostics(let value): try put("diagnostics", value, in: &container)
        case .history(let value): try put("history", value, in: &container)
        case .unknown(let name):
            try container.encode(name, forKey: .slice)
            try container.encode(JSONValue.null, forKey: .value)
        }
    }

    private func put<Value: Encodable>(
        _ name: String,
        _ value: Value,
        in container: inout KeyedEncodingContainer<CodingKeys>
    ) throws {
        try container.encode(name, forKey: .slice)
        try container.encode(value, forKey: .value)
    }
}

public enum Message: Equatable, Sendable {
    case snapshot(rev: UInt64, state: WireState)
    case slice(rev: UInt64, slice: WireSlice)
    case notice(rev: UInt64, notice: WireNotice)

    public var rev: UInt64 {
        switch self {
        case .snapshot(let rev, _), .slice(let rev, _), .notice(let rev, _): rev
        }
    }

    public init(json text: String) throws {
        self = try JSONDecoder().decode(Message.self, from: Data(text.utf8))
    }

    public func jsonString() throws -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        return String(decoding: try encoder.encode(self), as: UTF8.self)
    }
}

extension Message: Codable {
    private enum CodingKeys: String, CodingKey {
        case type
        case rev
        case state
        case notice
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(String.self, forKey: .type)
        let rev = try container.decode(UInt64.self, forKey: .rev)
        switch type {
        case "snapshot":
            self = .snapshot(rev: rev, state: try container.decode(WireState.self, forKey: .state))
        case "slice":
            self = .slice(rev: rev, slice: try WireSlice(from: decoder))
        case "notice":
            self = .notice(rev: rev, notice: try container.decode(WireNotice.self, forKey: .notice))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type, in: container, debugDescription: "unknown message type \(type)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(rev, forKey: .rev)
        switch self {
        case .snapshot(_, let state):
            try container.encode("snapshot", forKey: .type)
            try container.encode(state, forKey: .state)
        case .slice(_, let slice):
            try container.encode("slice", forKey: .type)
            try slice.encode(to: encoder)
        case .notice(_, let notice):
            try container.encode("notice", forKey: .type)
            try container.encode(notice, forKey: .notice)
        }
    }
}
