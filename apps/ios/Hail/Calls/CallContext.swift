import HailModel
import SwiftUI

@MainActor
struct CallContext {
    let presenter: CallPresenter
    let state: WireState
    let nowMs: UInt64

    func account(_ call: WireCall) -> WireAccount? {
        state.accounts.first { $0.id == call.accountId }
    }

    func party(_ call: WireCall) -> CallParty {
        CallParty(name: call.displayName, peer: call.peer)
    }

    func stats(_ call: WireCall) -> WireCallStats? {
        state.diagnostics.stats[call.id]
    }

    func encryption(_ call: WireCall) -> CallEncryption {
        CallEncryption(stats: stats(call), account: account(call))
    }

    func status(_ call: WireCall) -> CallStatus {
        CallStatus(
            call: call, heldSince: presenter.tracker.heldSince[call.id], nowMs: nowMs)
    }

    func lineTitle(_ call: WireCall) -> String {
        guard let label = account(call)?.label, !label.isEmpty else {
            return L10n.format("ios.calls.line_only", String(call.line))
        }
        return L10n.format("ios.calls.line", String(call.line), label)
    }

    func subtitle(_ call: WireCall) -> String {
        let party = party(call)
        let label = account(call)?.label ?? ""
        let lead =
            party.name == nil
            ? nil
            : (party.isExtension
                ? L10n.format("ios.calls.extension", party.number) : party.number)
        switch (lead, label.isEmpty) {
        case (let lead?, false): return L10n.format("ios.calls.via", lead, label)
        case (let lead?, true): return lead
        case (nil, false): return L10n.format("ios.calls.via_only", label)
        case (nil, true): return ""
        }
    }

    func statusText(_ call: WireCall) -> String {
        switch status(call) {
        case .calling: L10n.string("ios.calls.status.calling")
        case .ringing: L10n.string("ios.calls.status.ringing")
        case .connecting: L10n.string("ios.calls.status.connecting")
        case .talking(let seconds):
            L10n.format("ios.calls.status.talking", CallClock.timer(seconds))
        case .onHold(let seconds):
            L10n.format("ios.calls.status.on_hold", CallClock.timer(seconds))
        case .puttingOnHold: L10n.string("ios.calls.status.holding")
        case .ending: L10n.string("ios.calls.status.ending")
        }
    }

    func qualityText(_ call: WireCall) -> String? {
        guard let quality = CallQuality(score: stats(call)?.estimatedMos) else {
            return nil
        }
        return L10n.string(Self.qualityKey(quality))
    }

    static func qualityKey(_ quality: CallQuality) -> String {
        switch quality {
        case .good: "ios.calls.quality.good"
        case .fair: "ios.calls.quality.fair"
        case .poor: "ios.calls.quality.poor"
        }
    }

    func timerSeconds(_ call: WireCall) -> Int {
        call.answeredAtMs.map { CallClock.seconds(from: $0, to: nowMs) } ?? 0
    }
}
