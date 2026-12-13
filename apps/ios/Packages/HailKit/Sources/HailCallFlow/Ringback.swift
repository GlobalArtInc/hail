import HailModel

public enum Ringback {
    public static func wanted(calls: [WireCall], audioActive: Bool) -> Bool {
        guard audioActive else {
            return false
        }
        let talking = calls.contains { call in
            guard call.phase == .established else {
                return false
            }
            switch call.media {
            case .held, .holdPending: return false
            case .live, .resumePending, .unknown: return true
            }
        }
        guard !talking else {
            return false
        }
        let setup = calls.filter { call in
            guard call.direction == .outgoing, !call.ending else {
                return false
            }
            switch call.phase {
            case .calling, .ringing, .earlyMedia: return true
            case .incoming, .answering, .established, .unknown: return false
            }
        }
        return setup.contains { $0.phase == .ringing }
            && !setup.contains { $0.phase == .earlyMedia }
    }
}
