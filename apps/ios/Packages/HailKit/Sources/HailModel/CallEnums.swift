public enum WireCallDirection: WireEnum {
    case incoming
    case outgoing
    case unknown(String)

    public static let known: [String: WireCallDirection] = [
        "incoming": .incoming,
        "outgoing": .outgoing,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireCallPhase: WireEnum {
    case incoming
    case answering
    case calling
    case ringing
    case earlyMedia
    case established
    case unknown(String)

    public static let known: [String: WireCallPhase] = [
        "incoming": .incoming,
        "answering": .answering,
        "calling": .calling,
        "ringing": .ringing,
        "early_media": .earlyMedia,
        "established": .established,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireCallMedia: WireEnum {
    case live
    case holdPending
    case held
    case resumePending
    case unknown(String)

    public static let known: [String: WireCallMedia] = [
        "live": .live,
        "hold_pending": .holdPending,
        "held": .held,
        "resume_pending": .resumePending,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireTransferKind: WireEnum {
    case noTransfer
    case blind
    case consulting
    case attended
    case unknown(String)

    public static let known: [String: WireTransferKind] = [
        "none": .noTransfer,
        "blind": .blind,
        "consulting": .consulting,
        "attended": .attended,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireTransferStage: WireEnum {
    case requested
    case trying
    case ringing
    case succeeded
    case unknown(String)

    public static let known: [String: WireTransferStage] = [
        "requested": .requested,
        "trying": .trying,
        "ringing": .ringing,
        "succeeded": .succeeded,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}

public enum WireCallFailureReason: WireEnum {
    case rejected
    case busy
    case noAnswer
    case failed
    case network
    case other
    case unknown(String)

    public static let known: [String: WireCallFailureReason] = [
        "rejected": .rejected,
        "busy": .busy,
        "no_answer": .noAnswer,
        "failed": .failed,
        "network": .network,
        "other": .other,
    ]

    public var unknownValue: String? {
        if case .unknown(let value) = self {
            return value
        }
        return nil
    }
}
