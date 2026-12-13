import HailModel

enum CallStatus: Equatable {
    case calling
    case ringing
    case connecting
    case talking(seconds: Int)
    case onHold(seconds: Int)
    case puttingOnHold
    case ending

    init(call: WireCall, heldSince: UInt64?, nowMs: UInt64) {
        if call.ending {
            self = .ending
            return
        }
        switch call.phase {
        case .calling:
            self = .calling
        case .ringing, .earlyMedia, .incoming:
            self = .ringing
        case .answering:
            self = .connecting
        case .established, .unknown:
            switch call.media {
            case .held:
                self = .onHold(
                    seconds: heldSince.map { CallClock.seconds(from: $0, to: nowMs) } ?? 0)
            case .holdPending:
                self = .puttingOnHold
            case .live, .resumePending, .unknown:
                self = .talking(
                    seconds: call.answeredAtMs.map { CallClock.seconds(from: $0, to: nowMs) } ?? 0)
            }
        }
    }
}

enum CallControlBlock: Equatable {
    case notAnswered
    case twoCallsOnly
}

struct CallControlAvailability: Equatable {
    let canHold: Bool
    let canAdd: Bool
    let canTransfer: Bool
    let block: CallControlBlock?

    init(call: WireCall, twoCalls: Bool) {
        let established = call.phase == .established && !call.ending
        let idle = call.transfer.kind == .noTransfer
        let settled = call.media != .holdPending && call.media != .resumePending
        canHold = established && idle && settled
        canAdd = established && idle && !twoCalls
        canTransfer = established && idle
        if !established {
            block = .notAnswered
        } else if twoCalls {
            block = .twoCallsOnly
        } else {
            block = nil
        }
    }
}

enum CallMode: Equatable {
    case none
    case single(WireCall)
    case two(active: WireCall, held: WireCall)
    case consult(original: WireCall, leg: WireCall)
}

struct CallLines: Equatable {
    let live: [WireCall]
    let incoming: [WireCall]

    init(_ calls: [WireCall]) {
        let sorted = calls.sorted { $0.line < $1.line }
        incoming = sorted.filter { $0.phase == .incoming && !$0.ending }
        live = sorted.filter { $0.phase != .incoming }
    }

    var ringing: WireCall? { live.isEmpty ? incoming.first : nil }

    var waiting: WireCall? { live.isEmpty ? nil : incoming.first }

    var mode: CallMode {
        if let pair = consultPair {
            return .consult(original: pair.original, leg: pair.leg)
        }
        guard let first = live.first else {
            return .none
        }
        guard live.count > 1 else {
            return .single(first)
        }
        let active = live.first { $0.media == .live || $0.media == .resumePending } ?? first
        let held = live.first { $0.id != active.id } ?? first
        return .two(active: active, held: held)
    }

    private var consultPair: (original: WireCall, leg: WireCall)? {
        for call in live {
            guard call.transfer.kind == .consulting || call.transfer.kind == .attended,
                let legId = call.transfer.consultId,
                let leg = live.first(where: { $0.id == legId })
            else {
                continue
            }
            return (call, leg)
        }
        return nil
    }
}

struct EndedCall: Equatable {
    let party: CallParty
    let peer: String
    let accountId: String
    let line: Int
    let seconds: Int?
    let transferred: Bool
}

struct FailedCall: Equatable {
    let party: CallParty
    let peer: String
    let accountId: String
    let line: Int?
    let status: Int?
    let text: CallFailureText
}

struct CallTracker: Equatable {
    private struct Seen: Equatable {
        let line: Int
        let name: String?
    }

    private static let seenLimit = 16

    private(set) var known: [String: WireCall] = [:]
    private(set) var heldSince: [String: UInt64] = [:]
    private(set) var ended: EndedCall?
    private(set) var failed: FailedCall?
    private(set) var awaitingFailure = false
    private var hungUp: Set<String> = []
    private var handledSeq: UInt64 = 0
    private var primed = false
    private var seen: [String: Seen] = [:]

    mutating func observe(calls: [WireCall], failure: WireCallFailure?, nowMs: UInt64) {
        if !primed {
            primed = true
            handledSeq = failure?.seq ?? 0
        }
        let present = Set(calls.map(\.id))
        if !present.isSubset(of: Set(known.keys)) {
            ended = nil
            failed = nil
            awaitingFailure = false
            handledSeq = max(handledSeq, failure?.seq ?? 0)
        }
        let gone = known.values.filter { !present.contains($0.id) }
        if gone.contains(where: { Self.unansweredDial($0) && !hungUp.contains($0.id) }) {
            awaitingFailure = true
        }
        hungUp.subtract(gone.map(\.id))
        if let finished = Self.finishedCall(among: gone) {
            ended = EndedCall(
                party: CallParty(name: finished.displayName, peer: finished.peer),
                peer: finished.peer, accountId: finished.accountId, line: finished.line,
                seconds: finished.answeredAtMs.map { CallClock.seconds(from: $0, to: nowMs) },
                transferred: finished.transfer.stage == .succeeded
                    || finished.transfer.kind == .attended)
            failed = nil
        }
        if let failure, failure.seq > handledSeq {
            handledSeq = failure.seq
            let origin = seen[Self.key(account: failure.accountId, peer: failure.peer)]
            awaitingFailure = false
            failed = FailedCall(
                party: CallParty(name: origin?.name, peer: failure.peer),
                peer: failure.peer, accountId: failure.accountId, line: origin?.line,
                status: failure.status, text: CallFailureText(failure))
            ended = nil
        }
        if calls.contains(where: { $0.phase != .incoming }) {
            ended = nil
        }
        remember(calls)
        known = Dictionary(uniqueKeysWithValues: calls.map { ($0.id, $0) })
        updateHeld(calls, nowMs: nowMs)
    }

    mutating func noteHangUp(_ id: String) {
        hungUp.insert(id)
    }

    mutating func expireAwaiting() {
        awaitingFailure = false
    }

    mutating func dismissEnded() {
        ended = nil
    }

    mutating func dismissFailed() {
        failed = nil
    }

    private static func finishedCall(among gone: [WireCall]) -> WireCall? {
        gone.filter { $0.consultFor == nil && $0.answeredAtMs != nil }
            .min { $0.line < $1.line }
    }

    private static func unansweredDial(_ call: WireCall) -> Bool {
        call.direction == .outgoing && call.answeredAtMs == nil && call.consultFor == nil
    }

    private static func key(account: String, peer: String) -> String {
        account + "|" + peer
    }

    private mutating func remember(_ calls: [WireCall]) {
        if seen.count > Self.seenLimit {
            seen.removeAll()
        }
        for call in calls {
            seen[Self.key(account: call.accountId, peer: call.peer)] = Seen(
                line: call.line, name: call.displayName)
        }
    }

    private mutating func updateHeld(_ calls: [WireCall], nowMs: UInt64) {
        var next: [String: UInt64] = [:]
        for call in calls where call.phase == .established {
            if call.media == .held || call.media == .holdPending {
                next[call.id] = heldSince[call.id] ?? nowMs
            }
        }
        heldSince = next
    }
}
