import Foundation
import HailModel

@MainActor
public final class CallCoordinator {
    private enum Direction {
        case incoming
        case outgoing
    }

    private enum Stage: Equatable {
        case awaitingAudio(accountId: String, target: String)
        case dialling
        case awaitingStartAction
        case ringing
        case answerAwaitingAudio(callId: String)
        case answering
        case live

        var hasAudioPath: Bool {
            switch self {
            case .dialling, .awaitingStartAction, .answering, .live: true
            case .awaitingAudio, .ringing, .answerAwaitingAudio: false
            }
        }
    }

    private struct Entry {
        let uuid: UUID
        let direction: Direction
        var callId: String?
        var stage: Stage
        var identity: CallIdentity?
        var kitHeld = false
        var kitMuted = false
        var coreHeld: Bool?
        var coreMuted: Bool?
        var seenInState = false
        var established = false
        var answered = false
        var connectedReported = false

        init(uuid: UUID, direction: Direction, callId: String?, stage: Stage) {
            self.uuid = uuid
            self.direction = direction
            self.callId = callId
            self.stage = stage
        }
    }

    private enum Purpose: Equatable {
        case dial
        case answer
        case hold(Bool)
        case mute(Bool)
        case dtmf
        case hangup
        case audioSession
    }

    private struct Pending {
        let purpose: Purpose
        let command: String
        var call: UUID?
        var action: UUID?
    }

    public static let maximumCalls = CallKitConfiguration.hail.maximumCallGroups
    private static let releasedConsultMemory = 8

    private let sink: any CommandSink
    private let reporter: any CallKitReporter
    private var entries: [Entry] = []
    private var pending: [CommandID: Pending] = [:]
    private var lastCommand: UInt64 = 0
    private var snapshot = CallSnapshot.empty
    private var retired: Set<String> = []
    private var vanishedDuringDial: Set<String> = []
    private var transferCalls: Set<String> = []
    private var releasedConsults: [UUID] = []
    private var startOutcomes: [UUID: StartOutcome] = [:]
    private var audioInterrupted = false

    public private(set) var audioActive = false
    public private(set) var lastFailure: CallFlowFailure?

    public init(sink: any CommandSink, reporter: any CallKitReporter) {
        self.sink = sink
        self.reporter = reporter
    }

    public var callCount: Int {
        entries.count
    }

    public func callId(for call: UUID) -> String? {
        entries.first { $0.uuid == call }?.callId
    }

    public func call(forCallId callId: String) -> UUID? {
        entries.first { $0.callId == callId }?.uuid
    }

    public func takeStartOutcomes() -> [UUID: StartOutcome] {
        defer { startOutcomes.removeAll() }
        return startOutcomes
    }

    public func perform(_ action: CallAction) {
        switch action.kind {
        case .start(let accountId, let target):
            start(action, accountId: accountId, target: target)
        case .answer:
            answer(action)
        case .end:
            end(action)
        case .hold(let held):
            hold(action, held: held)
        case .mute(let muted):
            mute(action, muted: muted)
        case .dtmf(let digits):
            dtmf(action, digits: digits)
        }
    }

    public func stateChanged(_ next: CallSnapshot) {
        let previous = snapshot
        snapshot = next
        let present = Set(next.calls.map(\.id))
        noteVanishedDials(previous: previous, present: present)
        noteTransferCalls(previous: previous)
        for uuid in entries.map(\.uuid) {
            guard let index = index(of: uuid), let callId = entries[index].callId else {
                continue
            }
            if present.contains(callId) {
                entries[index].seenInState = true
                sync(uuid)
            } else if entries[index].seenInState {
                endRemotely(uuid)
            }
        }
        retired.formIntersection(present)
        transferCalls.formIntersection(present)
        adoptNewCalls()
    }

    public func audioSessionActivated() {
        audioActive = true
        if audioInterrupted {
            audioInterrupted = false
            send(.audioSession(active: true), purpose: .audioSession, call: nil, action: nil)
        }
        for uuid in entries.map(\.uuid) {
            guard let index = index(of: uuid) else {
                continue
            }
            switch entries[index].stage {
            case .awaitingAudio(let accountId, let target):
                entries[index].stage = .dialling
                send(
                    .request(.callDial(accountId: accountId, target: target)),
                    purpose: .dial, call: uuid, action: nil)
            case .answerAwaitingAudio(let callId):
                entries[index].stage = .answering
                send(
                    .request(.callAnswer(callId: callId)), purpose: .answer, call: uuid,
                    action: nil)
            case .dialling, .awaitingStartAction, .ringing, .answering, .live:
                continue
            }
        }
    }

    public func audioSessionDeactivated() {
        audioActive = false
        guard !audioInterrupted, entries.contains(where: { $0.stage.hasAudioPath }) else {
            return
        }
        audioInterrupted = true
        send(.audioSession(active: false), purpose: .audioSession, call: nil, action: nil)
    }

    public func commandCompleted(_ id: CommandID, outcome: CommandOutcome) {
        guard let record = pending.removeValue(forKey: id) else {
            lastFailure = .unknownCommand(id)
            return
        }
        switch record.purpose {
        case .dial:
            dialCompleted(record, outcome: outcome)
        case .answer:
            answerCompleted(record, outcome: outcome)
        case .hold(let held):
            actionCompleted(record, outcome: outcome)
            if case .failed = outcome, let call = record.call, let index = index(of: call) {
                entries[index].kitHeld = !held
            }
        case .mute(let muted):
            actionCompleted(record, outcome: outcome)
            if case .failed = outcome, let call = record.call, let index = index(of: call) {
                entries[index].kitMuted = !muted
            }
        case .dtmf:
            actionCompleted(record, outcome: outcome)
        case .hangup, .audioSession:
            if case .failed(let failure) = outcome {
                lastFailure = .commandFailed(command: record.command, failure: failure)
            }
        }
    }

    public func callKitRejected(_ call: UUID) {
        guard let index = index(of: call) else {
            lastFailure = .unknownCall(call)
            return
        }
        lastFailure = .callKitRejected(call)
        let entry = release(at: index, outcome: .failed(.callKitRejected(call)))
        if entry.stage == .ringing, let callId = entry.callId {
            send(
                .request(.callDecline(callId: callId, busy: true)), purpose: .hangup, call: nil,
                action: nil)
        }
    }

    public func reset() {
        let ended = entries
        entries.removeAll()
        for id in pending.keys {
            pending[id]?.call = nil
            pending[id]?.action = nil
        }
        audioActive = false
        for entry in ended {
            guard let callId = entry.callId else {
                startOutcomes[entry.uuid] = .ended
                continue
            }
            retired.insert(callId)
            if let request = endRequest(for: entry, callId: callId) {
                send(.request(request), purpose: .hangup, call: nil, action: nil)
            }
        }
    }

    private func start(_ action: CallAction, accountId: String, target: String) {
        if let index = index(of: action.call) {
            guard entries[index].stage == .awaitingStartAction else {
                refuse(action, .notAllowed(action.call))
                return
            }
            entries[index].stage = .live
            reporter.reportOutgoingCallStartedConnecting(action.call)
            reporter.fulfill(action.id)
            sync(action.call)
            return
        }
        if releasedConsults.contains(action.call) {
            refuse(action, .unknownCall(action.call))
            return
        }
        guard entries.count < Self.maximumCalls else {
            refuse(action, .tooManyCalls)
            startOutcomes[action.call] = .failed(.tooManyCalls)
            return
        }
        guard audioActive else {
            entries.append(
                Entry(
                    uuid: action.call, direction: .outgoing, callId: nil,
                    stage: .awaitingAudio(accountId: accountId, target: target)))
            reporter.reportOutgoingCallStartedConnecting(action.call)
            reporter.fulfill(action.id)
            return
        }
        entries.append(
            Entry(uuid: action.call, direction: .outgoing, callId: nil, stage: .dialling))
        reporter.reportOutgoingCallStartedConnecting(action.call)
        send(
            .request(.callDial(accountId: accountId, target: target)), purpose: .dial,
            call: action.call, action: action.id)
    }

    private func answer(_ action: CallAction) {
        guard let index = knownIndex(action) else {
            return
        }
        guard entries[index].stage == .ringing, let callId = entries[index].callId else {
            refuse(action, .notAllowed(action.call))
            return
        }
        entries[index].answered = true
        guard audioActive else {
            entries[index].stage = .answerAwaitingAudio(callId: callId)
            reporter.fulfill(action.id)
            return
        }
        entries[index].stage = .answering
        send(
            .request(.callAnswer(callId: callId)), purpose: .answer, call: action.call,
            action: action.id)
    }

    private func end(_ action: CallAction) {
        guard let index = knownIndex(action) else {
            return
        }
        reporter.fulfill(action.id)
        let entry = release(at: index, outcome: .ended)
        if let callId = entry.callId, let request = endRequest(for: entry, callId: callId) {
            send(.request(request), purpose: .hangup, call: nil, action: nil)
        }
    }

    private func hold(_ action: CallAction, held: Bool) {
        guard let (index, callId) = liveCall(action) else {
            return
        }
        entries[index].kitHeld = held
        guard entries[index].coreHeld != held else {
            reporter.fulfill(action.id)
            return
        }
        let request: Request = held ? .callHold(callId: callId) : .callResume(callId: callId)
        send(.request(request), purpose: .hold(held), call: action.call, action: action.id)
    }

    private func mute(_ action: CallAction, muted: Bool) {
        guard let (index, callId) = liveCall(action) else {
            return
        }
        entries[index].kitMuted = muted
        guard entries[index].coreMuted != muted else {
            reporter.fulfill(action.id)
            return
        }
        send(
            .request(.callSetMute(callId: callId, muted: muted)), purpose: .mute(muted),
            call: action.call, action: action.id)
    }

    private func dtmf(_ action: CallAction, digits: String) {
        guard let (_, callId) = liveCall(action) else {
            return
        }
        send(
            .request(.callDtmf(callId: callId, digits: digits)), purpose: .dtmf,
            call: action.call, action: action.id)
    }

    private func dialCompleted(_ record: Pending, outcome: CommandOutcome) {
        guard let uuid = record.call, let index = index(of: uuid) else {
            hangUpOrphan(outcome)
            return
        }
        switch outcome {
        case .failed(let failure):
            failStart(
                uuid, action: record.action,
                failure: .commandFailed(command: record.command, failure: failure))
        case .succeeded(let value):
            guard let callId = value.objectValue?["callId"]?.stringValue else {
                failStart(
                    uuid, action: record.action,
                    failure: .invalidAnswer(command: record.command))
                return
            }
            entries[index].callId = callId
            entries[index].seenInState = snapshot.calls.contains { $0.id == callId }
            entries[index].stage = .live
            startOutcomes[uuid] = .placed
            if let action = record.action {
                reporter.fulfill(action)
            }
            if vanishedDuringDial.remove(callId) != nil {
                endRemotely(uuid)
            } else {
                sync(uuid)
            }
        }
    }

    private func hangUpOrphan(_ outcome: CommandOutcome) {
        guard case .succeeded(let value) = outcome,
            let callId = value.objectValue?["callId"]?.stringValue
        else {
            return
        }
        retired.insert(callId)
        guard vanishedDuringDial.remove(callId) == nil else {
            return
        }
        send(.request(.callHangup(callId: callId)), purpose: .hangup, call: nil, action: nil)
    }

    private func answerCompleted(_ record: Pending, outcome: CommandOutcome) {
        guard let uuid = record.call, let index = index(of: uuid) else {
            if case .failed(let failure) = outcome {
                lastFailure = .commandFailed(command: record.command, failure: failure)
            }
            return
        }
        switch outcome {
        case .failed(let failure):
            let callId = entries[index].callId
            failStart(
                uuid, action: record.action,
                failure: .commandFailed(command: record.command, failure: failure))
            if let callId, failure != .code(.notFound) {
                send(
                    .request(.callHangup(callId: callId)), purpose: .hangup, call: nil,
                    action: nil)
            }
        case .succeeded:
            if entries[index].stage == .answering {
                entries[index].stage = .live
            }
            if let action = record.action {
                reporter.fulfill(action)
            }
            sync(uuid)
        }
    }

    private func actionCompleted(_ record: Pending, outcome: CommandOutcome) {
        if case .failed(let failure) = outcome {
            lastFailure = .commandFailed(command: record.command, failure: failure)
        }
        guard let action = record.action else {
            return
        }
        switch outcome {
        case .succeeded: reporter.fulfill(action)
        case .failed: reporter.fail(action)
        }
    }

    private func failStart(_ uuid: UUID, action: UUID?, failure: CallFlowFailure) {
        lastFailure = failure
        guard let index = index(of: uuid) else {
            return
        }
        if let action {
            reporter.fail(action)
        }
        release(at: index, outcome: .failed(failure))
        reporter.reportEnded(uuid, reason: .failed)
    }

    private func endRemotely(_ uuid: UUID) {
        guard let index = index(of: uuid) else {
            return
        }
        let entry = release(at: index, outcome: .ended)
        let reason: CallEndReason
        if entry.established || entry.answered {
            reason = .remoteEnded
        } else {
            reason = entry.direction == .incoming ? .unanswered : .failed
        }
        reporter.reportEnded(uuid, reason: reason)
    }

    private func sync(_ uuid: UUID) {
        guard let index = index(of: uuid), let callId = entries[index].callId,
            let call = snapshot.calls.first(where: { $0.id == callId })
        else {
            return
        }
        var entry = entries[index]
        if call.phase == .established {
            entry.established = true
            if entry.stage == .answering {
                entry.stage = .live
            }
        }
        guard entry.stage != .awaitingStartAction else {
            entries[index] = entry
            return
        }
        let identity = CallIdentity(call: call, snapshot: snapshot)
        let identityChanged = entry.identity != identity
        entry.identity = identity
        let heldUpdate = mirror(
            Self.held(call.media), core: &entry.coreHeld, kit: &entry.kitHeld,
            inFlight: hasPending(uuid) { if case .hold = $0 { true } else { false } })
        let mutedUpdate = mirror(
            call.muted, core: &entry.coreMuted, kit: &entry.kitMuted,
            inFlight: hasPending(uuid) { if case .mute = $0 { true } else { false } })
        let connected =
            entry.direction == .outgoing && entry.stage == .live && entry.established
            && !entry.connectedReported
        if connected {
            entry.connectedReported = true
        }
        entries[index] = entry
        if identityChanged {
            reporter.updateIdentity(uuid, identity: identity)
        }
        if let heldUpdate {
            reporter.updateHeld(uuid, held: heldUpdate)
        }
        if let mutedUpdate {
            reporter.updateMuted(uuid, muted: mutedUpdate)
        }
        if connected {
            reporter.reportOutgoingCallConnected(uuid)
        }
    }

    private func mirror(_ value: Bool?, core: inout Bool?, kit: inout Bool, inFlight: Bool)
        -> Bool?
    {
        guard let value, value != core else {
            return nil
        }
        core = value
        guard value != kit, !inFlight else {
            return nil
        }
        kit = value
        return value
    }

    private static func held(_ media: WireCallMedia) -> Bool? {
        switch media {
        case .held, .holdPending: true
        case .live, .resumePending: false
        case .unknown: nil
        }
    }

    private func adoptNewCalls() {
        for call in snapshot.calls {
            let known = entries.contains { $0.callId == call.id }
            guard !known, !retired.contains(call.id), !call.ending else {
                continue
            }
            if call.direction == .incoming, call.phase == .incoming {
                if snapshot.doNotDisturb {
                    retired.insert(call.id)
                    continue
                }
                guard entries.count < Self.maximumCalls else {
                    continue
                }
                adopt(call, direction: .incoming, stage: .ringing)
            } else if call.direction == .outgoing,
                call.consultFor != nil || transferCalls.contains(call.id)
            {
                guard entries.count < Self.maximumCalls else {
                    continue
                }
                adopt(call, direction: .outgoing, stage: .awaitingStartAction)
            }
        }
    }

    private func adopt(_ call: WireCall, direction: Direction, stage: Stage) {
        let identity = CallIdentity(call: call, snapshot: snapshot)
        var entry = Entry(uuid: UUID(), direction: direction, callId: call.id, stage: stage)
        entry.identity = identity
        entry.seenInState = true
        entry.coreHeld = Self.held(call.media)
        entry.kitHeld = entry.coreHeld ?? false
        entry.coreMuted = call.muted
        entry.kitMuted = call.muted
        entries.append(entry)
        switch direction {
        case .incoming: reporter.reportNewIncomingCall(entry.uuid, identity: identity)
        case .outgoing: reporter.requestOutgoingCall(entry.uuid, identity: identity)
        }
    }

    private func noteTransferCalls(previous: CallSnapshot) {
        let answered = Set(previous.calls.compactMap(\.transferRequest?.id))
            .subtracting(snapshot.calls.compactMap(\.transferRequest?.id))
        guard !answered.isEmpty else {
            return
        }
        let seen = Set(previous.calls.map(\.id))
        for call in snapshot.calls
        where call.direction == .outgoing && call.consultFor == nil && !seen.contains(call.id) {
            transferCalls.insert(call.id)
        }
    }

    private func noteVanishedDials(previous: CallSnapshot, present: Set<String>) {
        guard pending.values.contains(where: { $0.purpose == .dial }) else {
            vanishedDuringDial.removeAll()
            return
        }
        for call in previous.calls where call.direction == .outgoing && !present.contains(call.id) {
            guard !entries.contains(where: { $0.callId == call.id }) else {
                continue
            }
            vanishedDuringDial.insert(call.id)
        }
    }

    private func endRequest(for entry: Entry, callId: String) -> Request? {
        switch entry.stage {
        case .ringing, .answerAwaitingAudio: .callDecline(callId: callId)
        case .awaitingStartAction, .answering, .live: .callHangup(callId: callId)
        case .awaitingAudio, .dialling: nil
        }
    }

    @discardableResult
    private func release(at index: Int, outcome: StartOutcome) -> Entry {
        let entry = entries.remove(at: index)
        if let callId = entry.callId {
            retired.insert(callId)
        } else {
            startOutcomes[entry.uuid] = outcome
        }
        if entry.stage == .awaitingStartAction {
            releasedConsults.append(entry.uuid)
            if releasedConsults.count > Self.releasedConsultMemory {
                releasedConsults.removeFirst()
            }
        }
        var orphaned: [(CommandID, UUID)] = []
        for (id, record) in pending where record.call == entry.uuid {
            if let action = record.action {
                orphaned.append((id, action))
            }
            pending[id]?.call = nil
            pending[id]?.action = nil
        }
        for (_, action) in orphaned.sorted(by: { $0.0 < $1.0 }) {
            reporter.fail(action)
        }
        return entry
    }

    private func hasPending(_ call: UUID, where matches: (Purpose) -> Bool) -> Bool {
        pending.values.contains { $0.call == call && matches($0.purpose) }
    }

    private func index(of call: UUID) -> Int? {
        entries.firstIndex { $0.uuid == call }
    }

    private func knownIndex(_ action: CallAction) -> Int? {
        guard let index = index(of: action.call) else {
            refuse(action, .unknownCall(action.call))
            return nil
        }
        return index
    }

    private func liveCall(_ action: CallAction) -> (Int, String)? {
        guard let index = knownIndex(action) else {
            return nil
        }
        guard entries[index].stage == .live, let callId = entries[index].callId else {
            refuse(action, .notAllowed(action.call))
            return nil
        }
        return (index, callId)
    }

    private func refuse(_ action: CallAction, _ failure: CallFlowFailure) {
        lastFailure = failure
        reporter.fail(action.id)
    }

    private func send(_ command: CoreCommand, purpose: Purpose, call: UUID?, action: UUID?) {
        lastCommand += 1
        let id = CommandID(value: lastCommand)
        pending[id] = Pending(purpose: purpose, command: command.name, call: call, action: action)
        sink.send(command, id: id)
    }
}
