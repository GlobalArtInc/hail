import HailModel
import SwiftUI

struct CallControlsGrid: View {
    let context: CallContext
    let call: WireCall
    var twoCalls = false
    var limited = false

    @Environment(\.audioRoutes) private var routes
    @Environment(\.dynamicTypeSize) private var typeSize

    private var presenter: CallPresenter { context.presenter }
    private var availability: CallControlAvailability {
        CallControlAvailability(call: call, twoCalls: twoCalls)
    }
    private var held: Bool { call.media == .held || call.media == .holdPending }

    var body: some View {
        VStack(spacing: 12) {
            if let hint = hintText, !limited {
                Text(hint)
                    .hailSecondary()
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 24)
            }
            if typeSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 12) { items }
                    .padding(.horizontal, 24)
            } else {
                LazyVGrid(
                    columns: Array(repeating: GridItem(.fixed(96), spacing: 24), count: 3),
                    spacing: 20
                ) { items }
            }
        }
    }

    private var hintText: String? {
        switch availability.block {
        case .notAnswered: L10n.string("ios.calls.hint.not_answered")
        case .twoCallsOnly: L10n.string("ios.calls.hint.two_calls")
        case nil: nil
        }
    }

    @ViewBuilder
    private var items: some View {
        CallControlButton(
            symbol: .glyph(call.muted ? .micOff : .mic), title: L10n.string("ios.calls.mute"),
            pressed: call.muted
        ) {
            presenter.setMuted(call, muted: !call.muted)
        }
        CallControlButton(
            symbol: .icon(.keypad), title: L10n.string("ios.calls.keypad")
        ) {
            presenter.panel = .keypad
        }
        .disabled(call.phase == .incoming)
        outputControl
        if !limited {
            CallControlButton(
                symbol: .glyph(.pause), title: L10n.string("ios.calls.hold"), pressed: held
            ) {
                presenter.setHeld(call, held: !held)
            }
            .disabled(!availability.canHold && !held)
            CallControlButton(
                symbol: .glyph(.plus), title: L10n.string("ios.calls.add")
            ) {
                presenter.panel = .add
            }
            .disabled(!availability.canAdd)
            CallControlButton(
                symbol: .glyph(.transfer), title: L10n.string("ios.calls.transfer")
            ) {
                presenter.panel = .transfer
            }
            .disabled(!availability.canTransfer)
        }
    }

    @ViewBuilder
    private var outputControl: some View {
        let snapshot = routes.snapshot
        let current = snapshot.routes.first { $0.id == snapshot.currentId }
        let hasHeadset = snapshot.routes.contains {
            $0.kind == .bluetooth || $0.kind == .wired || $0.kind == .other
        }
        if hasHeadset {
            CallControlButton(
                symbol: Self.symbol(for: current?.kind), title: Self.audioTitle(current?.kind)
            ) {
                presenter.panel = .audio
            }
            .accessibilityLabel(
                L10n.format(
                    "ios.calls.audio.current", current?.name ?? L10n.string("ios.calls.audio")))
        } else {
            let on = current?.kind == .speaker
            CallControlButton(
                symbol: .glyph(.speaker), title: L10n.string("ios.calls.speaker"), pressed: on
            ) {
                presenter.setSpeaker(!on, routes: routes)
            }
        }
    }

    static func symbol(for kind: AudioRouteKind?) -> CallSymbol {
        switch kind {
        case .bluetooth: .glyph(.bluetooth)
        case .wired: .glyph(.headphones)
        case .speaker: .glyph(.speaker)
        case .receiver, .other, nil: .icon(.phone)
        }
    }

    static func audioTitle(_ kind: AudioRouteKind?) -> String {
        switch kind {
        case .bluetooth, .wired: L10n.string("ios.calls.headset")
        default: L10n.string("ios.calls.audio")
        }
    }
}

struct CallEndButton: View {
    let context: CallContext
    let call: WireCall

    var body: some View {
        let outgoingRinging = call.direction == .outgoing && call.phase != .established
        RoundCallButton(
            symbol: .glyph(.phoneDown),
            title: L10n.string(outgoingRinging ? "ios.calls.cancel" : "ios.calls.end"),
            fill: Color(.dangerSolid)
        ) {
            context.presenter.end(call)
        }
    }
}
