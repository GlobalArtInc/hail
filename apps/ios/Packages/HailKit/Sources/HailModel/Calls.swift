public struct WireTransfer: Codable, Hashable, Sendable {
    public var kind: WireTransferKind
    public var stage: WireTransferStage?
    public var consultId: String?

    public init(kind: WireTransferKind, stage: WireTransferStage?, consultId: String?) {
        self.kind = kind
        self.stage = stage
        self.consultId = consultId
    }
}

public struct WireTransferRequest: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var target: String

    public init(id: String, target: String) {
        self.id = id
        self.target = target
    }
}

public struct WireCall: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var line: Int
    public var accountId: String
    public var direction: WireCallDirection
    public var peer: String
    public var displayName: String?
    public var phase: WireCallPhase
    public var media: WireCallMedia
    public var remoteHold: Bool
    public var muted: Bool
    public var ending: Bool
    public var startedAtMs: UInt64
    public var answeredAtMs: UInt64?
    public var transfer: WireTransfer
    public var consultFor: String?
    public var transferRequest: WireTransferRequest?

    public init(
        id: String,
        line: Int,
        accountId: String,
        direction: WireCallDirection,
        peer: String,
        displayName: String?,
        phase: WireCallPhase,
        media: WireCallMedia,
        remoteHold: Bool,
        muted: Bool,
        ending: Bool,
        startedAtMs: UInt64,
        answeredAtMs: UInt64?,
        transfer: WireTransfer,
        consultFor: String?,
        transferRequest: WireTransferRequest?
    ) {
        self.id = id
        self.line = line
        self.accountId = accountId
        self.direction = direction
        self.peer = peer
        self.displayName = displayName
        self.phase = phase
        self.media = media
        self.remoteHold = remoteHold
        self.muted = muted
        self.ending = ending
        self.startedAtMs = startedAtMs
        self.answeredAtMs = answeredAtMs
        self.transfer = transfer
        self.consultFor = consultFor
        self.transferRequest = transferRequest
    }
}

public struct WireCallFailure: Codable, Hashable, Sendable {
    public var seq: UInt64
    public var peer: String
    public var accountId: String
    public var reason: WireCallFailureReason
    public var status: Int?

    public init(
        seq: UInt64,
        peer: String,
        accountId: String,
        reason: WireCallFailureReason,
        status: Int?
    ) {
        self.seq = seq
        self.peer = peer
        self.accountId = accountId
        self.reason = reason
        self.status = status
    }
}
