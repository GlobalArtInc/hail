public struct WireHistoryEntry: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var kind: WireHistoryKind
    public var peer: String
    public var displayName: String?
    public var accountId: String
    public var startedAtMs: UInt64
    public var durationMs: UInt64
    public var connected: Bool
    public var reason: String
    public var sipStatus: Int?

    public init(
        id: String,
        kind: WireHistoryKind,
        peer: String,
        displayName: String?,
        accountId: String,
        startedAtMs: UInt64,
        durationMs: UInt64,
        connected: Bool,
        reason: String,
        sipStatus: Int?
    ) {
        self.id = id
        self.kind = kind
        self.peer = peer
        self.displayName = displayName
        self.accountId = accountId
        self.startedAtMs = startedAtMs
        self.durationMs = durationMs
        self.connected = connected
        self.reason = reason
        self.sipStatus = sipStatus
    }
}

public struct WireHistoryPage: Codable, Hashable, Sendable {
    public var entries: [WireHistoryEntry]
    public var nextCursor: String?

    public init(entries: [WireHistoryEntry], nextCursor: String?) {
        self.entries = entries
        self.nextCursor = nextCursor
    }
}

public struct WireDirectoryEntry: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var extensions: [String]
    public var email: String?
    public var department: String?
    public var avatar: String?
    public var source: String

    public init(
        id: String,
        name: String,
        extensions: [String],
        email: String?,
        department: String?,
        avatar: String? = nil,
        source: String
    ) {
        self.id = id
        self.name = name
        self.extensions = extensions
        self.email = email
        self.department = department
        self.avatar = avatar
        self.source = source
    }
}

public struct WireDirectoryPage: Codable, Hashable, Sendable {
    public var entries: [WireDirectoryEntry]
    public var nextCursor: String?

    public init(entries: [WireDirectoryEntry], nextCursor: String?) {
        self.entries = entries
        self.nextCursor = nextCursor
    }
}

public enum WireDirectoryResult: Hashable, Sendable {
    case page(WireDirectoryPage)
    case rateLimited(retryAfterSecs: Int?)
    case unavailable(retryAfterSecs: Int?)
    case superseded
    case unknown(String)
}

extension WireDirectoryResult: Decodable {
    private enum CodingKeys: String, CodingKey {
        case status
        case retryAfterSecs
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let status = try container.decode(String.self, forKey: .status)
        let retryAfterSecs = try container.decodeIfPresent(Int.self, forKey: .retryAfterSecs)
        switch status {
        case "ok": self = .page(try WireDirectoryPage(from: decoder))
        case "rate_limited": self = .rateLimited(retryAfterSecs: retryAfterSecs)
        case "unavailable": self = .unavailable(retryAfterSecs: retryAfterSecs)
        case "superseded": self = .superseded
        default: self = .unknown(status)
        }
    }
}

public struct WireDialResult: Codable, Hashable, Sendable {
    public var callId: String

    public init(callId: String) {
        self.callId = callId
    }
}

public struct WireCreatedAccount: Codable, Hashable, Sendable {
    public var id: String

    public init(id: String) {
        self.id = id
    }
}
