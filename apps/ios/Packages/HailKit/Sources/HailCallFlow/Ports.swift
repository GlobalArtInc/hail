import Foundation
import HailModel

public struct CommandID: Hashable, Comparable, Sendable, CustomStringConvertible {
    public let value: UInt64

    init(value: UInt64) {
        self.value = value
    }

    public var description: String { "command \(value)" }

    public static func < (lhs: CommandID, rhs: CommandID) -> Bool {
        lhs.value < rhs.value
    }
}

public enum CoreCommand: Equatable, Sendable, CustomStringConvertible {
    case request(Request)
    case audioSession(active: Bool)

    public var name: String {
        switch self {
        case .request(let request): request.command
        case .audioSession: "audio_session"
        }
    }

    public var description: String { name }
}

public enum CommandOutcome: Equatable, Sendable {
    case succeeded(JSONValue)
    case failed(CoreFailure)
}

@MainActor
public protocol CommandSink: AnyObject {
    func send(_ command: CoreCommand, id: CommandID)
}

@MainActor
public protocol CallKitReporter: AnyObject {
    func reportNewIncomingCall(_ call: UUID, identity: CallIdentity)
    func requestOutgoingCall(_ call: UUID, identity: CallIdentity)
    func reportOutgoingCallStartedConnecting(_ call: UUID)
    func reportOutgoingCallConnected(_ call: UUID)
    func reportEnded(_ call: UUID, reason: CallEndReason)
    func fulfill(_ action: UUID)
    func fail(_ action: UUID)
    func updateIdentity(_ call: UUID, identity: CallIdentity)
    func updateHeld(_ call: UUID, held: Bool)
    func updateMuted(_ call: UUID, muted: Bool)
}
