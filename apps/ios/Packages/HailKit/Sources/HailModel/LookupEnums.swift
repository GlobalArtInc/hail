public enum WireHistoryKind: WireEnum {
    case outgoing
    case answered
    case missed
    case rejected
    case unknown(String)

    public static let known: [String: WireHistoryKind] = [
        "outgoing": .outgoing,
        "answered": .answered,
        "missed": .missed,
        "rejected": .rejected,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireAudioRole: WireEnum {
    case capture
    case playback
    case ring
    case unknown(String)

    public static let known: [String: WireAudioRole] = [
        "capture": .capture,
        "playback": .playback,
        "ring": .ring,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum NoticeKind: WireEnum {
    case incomingRefused
    case callEnded
    case transferCompleted
    case transferFailed
    case commandFailed
    case transferRequested
    case unknown(String)

    public static let known: [String: NoticeKind] = [
        "incoming_refused": .incomingRefused,
        "call_ended": .callEnded,
        "transfer_completed": .transferCompleted,
        "transfer_failed": .transferFailed,
        "command_failed": .commandFailed,
        "transfer_requested": .transferRequested,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}
