import Foundation
import HailCallFlow
import HailModel
import Testing

enum Event: Equatable {
    case command(CoreCommand)
    case incoming(UUID, CallIdentity)
    case requestOutgoing(UUID, CallIdentity)
    case startedConnecting(UUID)
    case connected(UUID)
    case ended(UUID, CallEndReason)
    case fulfilled(UUID)
    case failed(UUID)
    case identity(UUID, CallIdentity)
    case held(UUID, Bool)
    case muted(UUID, Bool)
}

@MainActor
final class Recorder: CommandSink, CallKitReporter {
    private(set) var events: [Event] = []
    private var sent: [(CoreCommand, CommandID)] = []

    var commands: [CoreCommand] {
        events.compactMap { event in
            if case .command(let command) = event { command } else { nil }
        }
    }

    func clear() {
        events.removeAll()
    }

    func id(of command: CoreCommand) -> CommandID? {
        sent.last { $0.0 == command }?.1
    }

    func send(_ command: CoreCommand, id: CommandID) {
        sent.append((command, id))
        events.append(.command(command))
    }

    func reportNewIncomingCall(_ call: UUID, identity: CallIdentity) {
        events.append(.incoming(call, identity))
    }

    func requestOutgoingCall(_ call: UUID, identity: CallIdentity) {
        events.append(.requestOutgoing(call, identity))
    }

    func reportOutgoingCallStartedConnecting(_ call: UUID) {
        events.append(.startedConnecting(call))
    }

    func reportOutgoingCallConnected(_ call: UUID) {
        events.append(.connected(call))
    }

    func reportEnded(_ call: UUID, reason: CallEndReason) {
        events.append(.ended(call, reason))
    }

    func fulfill(_ action: UUID) {
        events.append(.fulfilled(action))
    }

    func fail(_ action: UUID) {
        events.append(.failed(action))
    }

    func updateIdentity(_ call: UUID, identity: CallIdentity) {
        events.append(.identity(call, identity))
    }

    func updateHeld(_ call: UUID, held: Bool) {
        events.append(.held(call, held))
    }

    func updateMuted(_ call: UUID, muted: Bool) {
        events.append(.muted(call, muted))
    }
}

struct MissingEvent: Error {}

func wireCall(
    _ id: String,
    _ direction: WireCallDirection,
    _ phase: WireCallPhase,
    media: WireCallMedia = .live,
    muted: Bool = false,
    displayName: String? = nil,
    peer: String = "sip:200@lab",
    account: String = "a1",
    consultFor: String? = nil
) -> WireCall {
    WireCall(
        id: id, line: 1, accountId: account, direction: direction, peer: peer,
        displayName: displayName, phase: phase, media: media, remoteHold: false, muted: muted,
        ending: false, startedAtMs: 1, answeredAtMs: nil,
        transfer: WireTransfer(kind: .noTransfer, stage: nil, consultId: nil),
        consultFor: consultFor, transferRequest: nil)
}

func snapshot(
    _ calls: [WireCall],
    labels: [String: String] = ["a1": "Office"],
    dnd: Bool = false,
    dev: Bool = false
) -> CallSnapshot {
    CallSnapshot(calls: calls, accountLabels: labels, doNotDisturb: dnd, devMode: dev)
}

let dialled: JSONValue = .object(["callId": .string("c1")])

func dial(_ target: String = "200") -> CoreCommand {
    .request(.callDial(accountId: "a1", target: target))
}

@MainActor
func establishOutgoing(_ coordinator: CallCoordinator, _ recorder: Recorder) throws -> UUID {
    let call = UUID()
    coordinator.perform(CallAction(call: call, kind: .start(accountId: "a1", target: "200")))
    coordinator.audioSessionActivated()
    let id = try #require(recorder.id(of: dial()))
    coordinator.commandCompleted(id, outcome: .succeeded(dialled))
    coordinator.stateChanged(snapshot([wireCall("c1", .outgoing, .established)]))
    return call
}
