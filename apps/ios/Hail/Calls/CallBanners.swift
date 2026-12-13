import HailModel
import SwiftUI

struct IncomingBar: View {
    let presenter: CallPresenter
    let state: WireState
    let call: WireCall

    var body: some View {
        let party = CallParty(name: call.displayName, peer: call.peer)
        let account = state.accounts.first { $0.id == call.accountId }?.label ?? ""
        VStack(alignment: .leading, spacing: 0) {
            Text(L10n.format("ios.calls.incoming.to", account))
                .hailSecondary()
                .padding(.bottom, 10)
            HStack(spacing: 12) {
                CallAvatar(initials: party.initials, size: 44)
                VStack(alignment: .leading, spacing: 0) {
                    Text(party.title)
                        .hailFont(20, weight: .semibold, lineHeight: 1.25)
                    if party.name != nil {
                        Text(
                            party.isExtension
                                ? L10n.format("ios.calls.extension", party.number) : party.number
                        )
                        .hailBody()
                        .foregroundStyle(Color(.text2))
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) { buttons }
                VStack(spacing: 12) { buttons }
            }
            .padding(.top, 16)
        }
        .padding(16)
        .background(Color(.surface), in: RoundedRectangle(cornerRadius: 16))
        .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(Color(.border), lineWidth: 1))
        .shadow(color: .black.opacity(0.12), radius: 16, y: 6)
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L10n.string("ios.calls.incoming.label"))
    }

    @ViewBuilder
    private var buttons: some View {
        Button {
            presenter.end(call)
        } label: {
            HStack(spacing: 8) {
                CallGlyphView(.phoneDown, size: 20)
                Text(L10n.string("ios.calls.decline"))
            }
        }
        .buttonStyle(BarActionStyle(fill: Color(.dangerSolid)))
        Button {
            presenter.answer(call)
        } label: {
            HStack(spacing: 8) {
                IconView(.phone, size: 20)
                Text(L10n.string("ios.calls.answer"))
            }
        }
        .buttonStyle(BarActionStyle(fill: Color(.successSolid)))
    }
}

struct BarActionStyle: ButtonStyle {
    let fill: Color

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .hailFont(16, weight: .medium, lineHeight: 1.2)
            .foregroundStyle(Color.white)
            .frame(maxWidth: .infinity, minHeight: 48)
            .background(fill, in: RoundedRectangle(cornerRadius: 8))
            .opacity(configuration.isPressed ? 0.85 : 1)
    }
}

struct ReturnToCallStrip: View {
    let presenter: CallPresenter
    let state: WireState
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        if let call = presenter.lines.live.first(where: { $0.phase == .established })
            ?? presenter.lines.live.first
        {
            Button {
                presenter.minimised = false
            } label: {
                TimelineView(.periodic(from: .now, by: 1)) { timeline in
                    content(call, now: timeline.date)
                }
            }
            .buttonStyle(.plain)
            .accessibilityLabel(L10n.string("ios.calls.return"))
            .accessibilityValue(CallParty(name: call.displayName, peer: call.peer).title)
        }
    }

    private func content(_ call: WireCall, now: Date) -> some View {
        let party = CallParty(name: call.displayName, peer: call.peer)
        let nowMs = UInt64(max(0, now.timeIntervalSince1970 * 1000))
        let seconds = call.answeredAtMs.map { CallClock.seconds(from: $0, to: nowMs) }
        let summary = seconds.map { party.title + " · " + CallClock.timer($0) } ?? party.title
        let layout =
            typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2))
            : AnyLayout(HStackLayout(spacing: 8))
        return layout {
            IconView(.phone, size: 20)
            Text(summary)
                .monospacedDigit()
                .lineLimit(typeSize.isAccessibilitySize ? 2 : 1)
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(L10n.string("ios.calls.return"))
        }
        .hailFont(15, weight: .semibold, lineHeight: 1.3)
        .foregroundStyle(Color.white)
        .padding(.horizontal, 16)
        .padding(.vertical, 4)
        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
        .background(Color(.successSolid))
    }
}

struct InsecureBanner: View {
    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            IconView(.lockOpen, size: 20)
                .foregroundStyle(Color(.warning))
            VStack(alignment: .leading, spacing: 0) {
                Text(L10n.string("ios.calls.insecure.title"))
                    .hailFont(15, weight: .semibold)
                Text(L10n.string("ios.calls.insecure.body"))
                    .hailFont(14)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(12)
        .background(Color(.warningSoft), in: RoundedRectangle(cornerRadius: 12))
        .padding(.horizontal, 12)
        .padding(.bottom, 8)
        .accessibilityElement(children: .combine)
    }
}
