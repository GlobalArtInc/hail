import Foundation
import HailModel

public struct CallAction: Equatable, Sendable {
    public enum Kind: Equatable, Sendable {
        case start(accountId: String, target: String)
        case answer
        case end
        case hold(Bool)
        case mute(Bool)
        case dtmf(String)
    }

    public var id: UUID
    public var call: UUID
    public var kind: Kind

    public init(id: UUID = UUID(), call: UUID, kind: Kind) {
        self.id = id
        self.call = call
        self.kind = kind
    }
}

public enum CallEndReason: Equatable, Sendable {
    case failed
    case remoteEnded
    case unanswered
}

public enum StartOutcome: Equatable, Sendable {
    case placed
    case failed(CallFlowFailure)
    case ended
}

public enum CallFlowFailure: Equatable, Sendable {
    case unknownCall(UUID)
    case notAllowed(UUID)
    case tooManyCalls
    case commandFailed(command: String, failure: CoreFailure)
    case invalidAnswer(command: String)
    case unknownCommand(CommandID)
    case callKitRejected(UUID)
}

public enum CallHandleKind: Equatable, Sendable {
    case phoneNumber
    case generic
}

public struct CallKitConfiguration: Equatable, Sendable {
    public var maximumCallGroups: Int
    public var maximumCallsPerCallGroup: Int
    public var supportsHolding: Bool
    public var supportsGrouping: Bool
    public var supportsDTMF: Bool
    public var supportsVideo: Bool
    public var handleKinds: [CallHandleKind]

    public static let hail = CallKitConfiguration(
        maximumCallGroups: 2,
        maximumCallsPerCallGroup: 1,
        supportsHolding: true,
        supportsGrouping: false,
        supportsDTMF: true,
        supportsVideo: false,
        handleKinds: [.phoneNumber, .generic]
    )
}

public struct CallSnapshot: Equatable, Sendable {
    public var calls: [WireCall]
    public var accountLabels: [String: String]
    public var doNotDisturb: Bool
    public var devMode: Bool

    public init(
        calls: [WireCall],
        accountLabels: [String: String],
        doNotDisturb: Bool,
        devMode: Bool
    ) {
        self.calls = calls
        self.accountLabels = accountLabels
        self.doNotDisturb = doNotDisturb
        self.devMode = devMode
    }

    public init(_ state: WireState) {
        self.init(
            calls: state.calls,
            accountLabels: Dictionary(
                state.accounts.map { ($0.id, $0.label) },
                uniquingKeysWith: { first, _ in first }
            ),
            doNotDisturb: state.doNotDisturb,
            devMode: state.session.server?.devMode ?? false
        )
    }

    static let empty = CallSnapshot(
        calls: [], accountLabels: [:], doNotDisturb: false, devMode: false)
}

public struct CallIdentity: Equatable, Sendable {
    public var name: String
    public var handle: String
    public var handleKind: CallHandleKind

    public init(name: String, handle: String, handleKind: CallHandleKind) {
        self.name = name
        self.handle = handle
        self.handleKind = handleKind
    }

    public init(call: WireCall, snapshot: CallSnapshot) {
        let handle = Self.handle(of: call.peer)
        let given = call.displayName?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        var name = given.isEmpty ? handle : given
        if snapshot.accountLabels.count >= 2, let label = snapshot.accountLabels[call.accountId],
            !label.isEmpty
        {
            name += " · " + label
        }
        if snapshot.devMode {
            name = "DEV · " + name
        }
        self.init(name: name, handle: handle, handleKind: Self.kind(of: handle))
    }

    public static func kind(of handle: String) -> CallHandleKind {
        let phoneCharacters = Set("+0123456789*#")
        let isPhone = !handle.isEmpty && handle.allSatisfy { phoneCharacters.contains($0) }
        return isPhone ? .phoneNumber : .generic
    }

    static func handle(of peer: String) -> String {
        var rest = Substring(peer)
        for scheme in ["sips:", "sip:", "tel:"] where rest.lowercased().hasPrefix(scheme) {
            rest = rest.dropFirst(scheme.count)
            break
        }
        let user = rest.prefix { $0 != "@" && $0 != ";" }
        return user.isEmpty ? peer : String(user).replacingOccurrences(of: "%23", with: "#")
    }
}
