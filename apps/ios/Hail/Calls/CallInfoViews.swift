import HailModel
import SwiftUI

struct CallInfo: View {
    let context: CallContext
    let call: WireCall
    var compact = false

    @Environment(\.callShortScreen) private var shortScreen

    private var party: CallParty { context.party(call) }
    private var encryption: CallEncryption { context.encryption(call) }
    private var held: Bool { call.media == .held || call.media == .holdPending }

    var body: some View {
        VStack(spacing: 0) {
            CallAvatar(initials: party.initials, size: compact || shortScreen ? 64 : 104)
                .padding(.vertical, compact || shortScreen ? 0 : 14)
            Text(party.title)
                .hailFont(28, weight: .semibold, lineHeight: 1.25)
                .multilineTextAlignment(.center)
                .padding(.top, 12)
                .accessibilityAddTraits(.isHeader)
            let subtitle = context.subtitle(call)
            if !subtitle.isEmpty {
                Text(subtitle)
                    .hailBody()
                    .foregroundStyle(Color(.text).opacity(0.88))
                    .multilineTextAlignment(.center)
                    .padding(.top, 2)
            }
            Text(context.statusText(call))
                .hailBody()
                .monospacedDigit()
                .multilineTextAlignment(.center)
                .padding(.top, 4)
                .accessibilityAddTraits(.updatesFrequently)
            if call.phase == .established {
                pills.padding(.top, 8)
            }
            notes
        }
        .padding(.horizontal, 24)
        .padding(.top, 16)
        .frame(maxWidth: .infinity)
    }

    private var pills: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { pillContent }
            VStack(spacing: 8) { pillContent }
        }
    }

    @ViewBuilder
    private var pillContent: some View {
        if held {
            CallPill(
                kind: .warning, symbol: .glyph(.pause), text: L10n.string("ios.calls.hold.pill"))
        } else {
            encryptionPill
            qualityPill
        }
    }

    @ViewBuilder
    private var encryptionPill: some View {
        switch encryption {
        case .encrypted:
            CallPill(
                kind: .success, symbol: .icon(.lock), text: L10n.string("ios.calls.encrypted"))
        case .notEncrypted:
            CallPill(
                kind: .warning, symbol: .icon(.lockOpen),
                text: L10n.string("ios.calls.not_encrypted"))
        case .unknown:
            EmptyView()
        }
    }

    @ViewBuilder
    private var qualityPill: some View {
        if let level = context.qualityText(call) {
            Button {
                context.presenter.panel = .diagnostics
            } label: {
                CallPill(
                    kind: .neutral, symbol: nil,
                    text: L10n.format("ios.calls.quality", level), chevron: true
                )
                .frame(minHeight: 44)
            }
            .buttonStyle(.plain)
            .accessibilityHint(L10n.string("ios.calls.open_diagnostics"))
        }
    }

    @ViewBuilder
    private var notes: some View {
        if held {
            Text(L10n.format("ios.calls.hold.note", party.title))
                .hailSecondary()
                .multilineTextAlignment(.center)
                .padding(.top, 8)
        }
        if call.remoteHold && !held {
            Text(L10n.string("ios.calls.remote_hold"))
                .hailFont(14, weight: .semibold)
                .foregroundStyle(Color(.text2))
                .multilineTextAlignment(.center)
                .padding(.top, 8)
        }
        if call.muted {
            Text(L10n.string("ios.calls.muted_note"))
                .hailFont(14, weight: .semibold)
                .foregroundStyle(Color(.text2))
                .multilineTextAlignment(.center)
                .padding(.top, 8)
        }
    }
}

struct CallCard: View {
    let context: CallContext
    let call: WireCall
    let active: Bool

    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let party = context.party(call)
        VStack(alignment: .leading, spacing: 6) {
            Text(context.lineTitle(call))
                .hailSecondary()
            let layout =
                typeSize.isAccessibilitySize
                ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
                : AnyLayout(HStackLayout(spacing: 12))
            layout {
                HStack(spacing: 12) {
                    CallAvatar(initials: party.initials, size: 40)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(party.title)
                            .hailFont(17, weight: .semibold, lineHeight: 1.3)
                        if active {
                            Text(context.statusText(call))
                                .hailBody()
                                .monospacedDigit()
                        } else {
                            CallPill(
                                kind: .warning, symbol: .glyph(.pause),
                                text: context.statusText(call))
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if active, context.encryption(call) == .encrypted {
                    CallPill(
                        kind: .success, symbol: .icon(.lock),
                        text: L10n.string("ios.calls.encrypted"))
                } else if !active {
                    swapButton(party: party)
                }
            }
        }
        .padding(12)
        .overlay(
            RoundedRectangle(cornerRadius: 12)
                .strokeBorder(
                    active ? Color(.accentSolid) : Color(.border), lineWidth: active ? 2 : 1)
        )
        .padding(.horizontal, 12)
        .padding(.bottom, 8)
        .accessibilityElement(children: active ? .combine : .contain)
        .accessibilityLabel(L10n.string(active ? "ios.calls.active" : "ios.calls.held"))
    }

    private func swapButton(party: CallParty) -> some View {
        Button {
            context.presenter.setHeld(call, held: false)
        } label: {
            HStack(spacing: 6) {
                CallGlyphView(.swap, size: 20)
                Text(L10n.string("ios.calls.swap"))
                    .hailFont(15, weight: .medium)
            }
            .foregroundStyle(Color(.text))
            .padding(.horizontal, 12)
            .frame(minHeight: 44)
            .overlay(
                RoundedRectangle(cornerRadius: 8)
                    .strokeBorder(Color(.borderStrong), lineWidth: 1)
            )
        }
        .buttonStyle(.plain)
        .accessibilityLabel(L10n.format("ios.calls.swap.to", party.title))
    }
}

struct WaitingCard: View {
    let context: CallContext
    let call: WireCall
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let party = context.party(call)
        let account = context.account(call)?.label ?? ""
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 12) {
                CallAvatar(initials: party.initials, size: 40)
                VStack(alignment: .leading, spacing: 0) {
                    Text(L10n.format("ios.calls.incoming.to", account))
                        .hailSecondary()
                    Text(party.title)
                        .hailFont(17, weight: .semibold, lineHeight: 1.3)
                    Text(
                        party.isExtension
                            ? L10n.format("ios.calls.extension", party.number) : party.number
                    )
                    .hailSecondary()
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            if typeSize.isAccessibilitySize {
                VStack(spacing: 8) { buttons }
            } else {
                HStack(spacing: 8) { buttons }
            }
        }
        .padding(12)
        .overlay(
            RoundedRectangle(cornerRadius: 12).strokeBorder(Color(.accentSolid), lineWidth: 2)
        )
        .padding(.horizontal, 12)
        .padding(.bottom, 8)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L10n.string("ios.calls.incoming.label"))
    }

    @ViewBuilder
    private var buttons: some View {
        Button(L10n.string("ios.calls.decline")) {
            context.presenter.end(call)
        }
        .buttonStyle(SolidActionStyle(fill: Color(.dangerSolid)))
        Button(L10n.string("ios.calls.hold_answer")) {
            context.presenter.answer(call)
        }
        .buttonStyle(SolidActionStyle(fill: Color(.successSolid)))
    }
}

struct SolidActionStyle: ButtonStyle {
    let fill: Color

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .hailFont(15, weight: .medium, lineHeight: 1.2)
            .foregroundStyle(Color.white)
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity, minHeight: 44)
            .background(fill, in: RoundedRectangle(cornerRadius: 8))
            .opacity(configuration.isPressed ? 0.85 : 1)
    }
}
