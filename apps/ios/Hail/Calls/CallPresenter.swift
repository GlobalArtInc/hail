import Foundation
import HailModel
import Observation
import os

struct CallMatch: Equatable, Identifiable {
    let id: String
    let name: String
    let number: String
    let detail: String

    var party: CallParty { CallParty(name: name, peer: number) }

    init?(_ entry: WireDirectoryEntry) {
        guard let number = entry.extensions.first else {
            return nil
        }
        id = entry.id
        name = entry.name
        self.number = number
        detail = [entry.department, L10n.format("ios.calls.extension", number)]
            .compactMap { $0 }
            .joined(separator: " · ")
    }
}

typealias CallDirectorySearch = @MainActor (String) async throws -> [CallMatch]

enum CallPanel: Equatable, Identifiable {
    case keypad
    case add
    case diagnostics
    case more
    case audio
    case transfer

    var id: Self { self }
}

#if DEBUG
    struct CallLaunchOptions: Equatable {
        var panel: CallPanel?
        var minimised = false
        var endedSeconds = 2.0
        var transferTarget: String?
        var sentDigits: String?
        var dialText: String?
        var autoPick = false

        static let standard = CallLaunchOptions()
    }
#endif

enum CallPhase: Equatable {
    case hidden
    case live
    case settling
    case ended
    case failed
}

@MainActor
@Observable
final class CallPresenter {
    private static let logger = Logger(subsystem: CoreLog.subsystem, category: "calls")

    private(set) var tracker = CallTracker()
    private(set) var lines = CallLines([])
    private(set) var sentDigits: [String: String] = [:]
    private(set) var transferTargets: [String: String] = [:]
    private(set) var commandFailed = false
    var minimised = false
    var panel: CallPanel?

    @ObservationIgnored let search: CallDirectorySearch
    @ObservationIgnored private let actions: any CallActions
    @ObservationIgnored private var endedSeconds = 2.0
    @ObservationIgnored private var digitQueue: Task<Void, Never>?
    @ObservationIgnored private var endedTimer: Task<Void, Never>?
    @ObservationIgnored private var settleTimer: Task<Void, Never>?
    @ObservationIgnored private var errorTimer: Task<Void, Never>?
    @ObservationIgnored private var knownLive: Set<String> = []
    @ObservationIgnored private var knownWaiting: String?

    #if DEBUG
        @ObservationIgnored private(set) var options = CallLaunchOptions.standard
        @ObservationIgnored private var seededTarget: String?
        @ObservationIgnored private var seededDigits: String?
        @ObservationIgnored private var seededMinimised = false
    #endif

    init(actions: any CallActions, search: @escaping CallDirectorySearch) {
        self.actions = actions
        self.search = search
    }

    #if DEBUG
        convenience init(
            actions: any CallActions, search: @escaping CallDirectorySearch,
            options: CallLaunchOptions
        ) {
            self.init(actions: actions, search: search)
            self.options = options
            minimised = options.minimised
            panel = options.panel
            endedSeconds = options.endedSeconds
            seededTarget = options.transferTarget
            seededDigits = options.sentDigits
            seededMinimised = options.minimised
        }
    #endif

    var phase: CallPhase {
        if !lines.live.isEmpty {
            return .live
        }
        if tracker.failed != nil {
            return .failed
        }
        if tracker.ended != nil {
            return .ended
        }
        return tracker.awaitingFailure ? .settling : .hidden
    }

    var coverShown: Bool {
        switch phase {
        case .hidden: false
        case .live, .settling: !minimised
        case .ended, .failed: true
        }
    }

    var stripShown: Bool { phase == .live && minimised }

    func setCoverShown(_ shown: Bool) {
        if !shown && phase == .live {
            minimised = true
            panel = nil
        }
    }

    func observe(calls: [WireCall], failure: WireCallFailure?) {
        for callId in actions.takeEndedByPerson() {
            tracker.noteHangUp(callId)
        }
        let nowMs = Self.nowMs()
        let hadFailure = tracker.failed != nil
        let wasSettling = tracker.awaitingFailure
        tracker.observe(calls: calls, failure: failure, nowMs: nowMs)
        if !hadFailure && tracker.failed != nil {
            minimised = false
        }
        if tracker.awaitingFailure && !wasSettling {
            armSettleTimer()
        }
        lines = CallLines(calls)
        let live = Set(lines.live.map(\.id))
        let waiting = lines.waiting?.id
        if !live.isSubset(of: knownLive) || (waiting != nil && waiting != knownWaiting) {
            minimised = false
        }
        knownLive = live
        knownWaiting = waiting
        let present = Set(calls.map(\.id))
        sentDigits = sentDigits.filter { present.contains($0.key) }
        transferTargets = transferTargets.filter { present.contains($0.key) }
        #if DEBUG
            applySeeds()
        #endif
        closeStalePanel()
        if phase == .ended {
            armEndedTimer()
        } else {
            endedTimer?.cancel()
            endedTimer = nil
        }
    }

    func dismissEnded() {
        endedTimer?.cancel()
        endedTimer = nil
        tracker.dismissEnded()
    }

    func dismissFailed() {
        tracker.dismissFailed()
    }

    func answer(_ call: WireCall) {
        run { try await $0.answer(callId: call.id) }
    }

    func end(_ call: WireCall) {
        tracker.noteHangUp(call.id)
        run { try await $0.end(callId: call.id) }
    }

    func setHeld(_ call: WireCall, held: Bool) {
        run { try await $0.setHeld(callId: call.id, held: held) }
    }

    func setMuted(_ call: WireCall, muted: Bool) {
        run { try await $0.setMuted(callId: call.id, muted: muted) }
    }

    func sendDigit(_ call: WireCall, digit: String) {
        commandFailed = false
        let actions = actions
        let previous = digitQueue
        digitQueue = Task {
            await previous?.value
            do {
                try await actions.sendDigits(callId: call.id, digits: digit)
                sentDigits[call.id, default: ""] += digit
            } catch {
                report(error)
            }
        }
    }

    func dial(accountId: String, target: String) {
        run { try await $0.dial(accountId: accountId, target: target) }
    }

    func callAgain(accountId: String, target: String) {
        dismissEnded()
        dismissFailed()
        dial(accountId: accountId, target: target)
    }

    func transferBlind(_ call: WireCall, target: String, name: String?) {
        transferTargets[call.id] = name ?? target
        run { try await $0.transferBlind(callId: call.id, target: target) }
    }

    func startConsult(_ call: WireCall, target: String, name: String?) {
        transferTargets[call.id] = name ?? target
        run {
            try await $0.startConsult(callId: call.id, accountId: call.accountId, target: target)
        }
    }

    func completeTransfer(_ original: WireCall) {
        run { try await $0.completeTransfer(callId: original.id) }
    }

    func cancelConsult(_ original: WireCall) {
        run { try await $0.cancelConsult(callId: original.id) }
    }

    func acceptTransferRequest(_ id: String) {
        run { try await $0.acceptTransferRequest(transferId: id) }
    }

    func rejectTransferRequest(_ id: String) {
        run { try await $0.rejectTransferRequest(transferId: id) }
    }

    func setSpeaker(_ on: Bool, routes: any AudioRouteControlling) {
        commandFailed = false
        Task {
            do {
                try await routes.setSpeaker(on)
            } catch {
                report(error)
            }
        }
    }

    func select(route: AudioRoute, routes: any AudioRouteControlling) {
        commandFailed = false
        Task {
            do {
                try await routes.select(routeId: route.id)
            } catch {
                report(error)
            }
        }
    }

    func dismissError() {
        commandFailed = false
    }

    private func run(_ operation: @escaping @MainActor (any CallActions) async throws -> Void) {
        commandFailed = false
        let actions = actions
        Task {
            do {
                try await operation(actions)
            } catch {
                report(error)
            }
        }
    }

    private func report(_ error: any Error) {
        commandFailed = true
        errorTimer?.cancel()
        errorTimer = Task {
            do {
                try await Task.sleep(for: .seconds(6))
            } catch {
                return
            }
            commandFailed = false
        }
        let code = (error as? CoreFailure)?.logCode ?? "unknown"
        Self.logger.error("a call command failed: \(code, privacy: .public)")
    }

    #if DEBUG
        private func applySeeds() {
            if let target = seededTarget,
                let call = lines.live.first(where: { $0.transfer.kind == .blind })
            {
                transferTargets[call.id] = target
                seededTarget = nil
            }
            if seededMinimised, !lines.live.isEmpty {
                minimised = true
                seededMinimised = false
            }
            if let digits = seededDigits, let call = lines.live.first {
                sentDigits[call.id] = digits
                seededDigits = nil
            }
        }
    #endif

    private func closeStalePanel() {
        let busy = lines.live.contains { $0.transfer.kind != .noTransfer }
        switch panel {
        case .transfer where busy, .add where lines.live.count > 1:
            panel = nil
        case nil:
            break
        default:
            if phase != .live {
                panel = nil
            }
        }
    }

    private func armSettleTimer() {
        settleTimer?.cancel()
        settleTimer = Task {
            do {
                try await Task.sleep(for: .seconds(1))
            } catch {
                return
            }
            tracker.expireAwaiting()
        }
    }

    private func armEndedTimer() {
        guard endedTimer == nil else {
            return
        }
        endedTimer = Task { [endedSeconds] in
            do {
                try await Task.sleep(for: .seconds(endedSeconds))
            } catch {
                return
            }
            dismissEnded()
        }
    }

    private static func nowMs() -> UInt64 {
        UInt64(max(0, Date().timeIntervalSince1970 * 1000))
    }
}
