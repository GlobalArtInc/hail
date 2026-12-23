import HailModel
import SwiftUI

struct LiveCallView: View {
    let presenter: CallPresenter
    let state: WireState

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { timeline in
            content(CallContext(presenter: presenter, state: state, nowMs: Self.ms(timeline.date)))
        }
        .sheet(item: sheet) { panel in
            sheetContent(panel)
                .safeAreaInset(edge: .top, spacing: 0) {
                    if presenter.commandFailed {
                        CommandFailedBanner()
                    }
                }
        }
    }

    private var sheet: Binding<CallPanel?> {
        Binding(
            get: {
                switch presenter.panel {
                case .more, .audio, .transfer: presenter.panel
                default: nil
                }
            },
            set: { if $0 == nil { presenter.panel = nil } })
    }

    @ViewBuilder
    private func content(_ context: CallContext) -> some View {
        let lines = presenter.lines
        switch (presenter.panel, lines.mode) {
        case (.keypad, .single(let call)), (.keypad, .two(let call, _)),
            (.keypad, .consult(_, let call)):
            KeypadPanel(context: context, call: call)
        case (.add, .single(let call)):
            AddCallPanel(context: context, call: call)
        case (.diagnostics, .single(let call)), (.diagnostics, .two(let call, _)),
            (.diagnostics, .consult(_, let call)):
            DiagnosticsView(context: context, call: call)
        case (_, .single(let call)):
            if call.transfer.kind == .blind {
                BlindTransferView(context: context, call: call)
            } else {
                SingleCallView(context: context, call: call, waiting: lines.waiting)
                    .background {
                        RadialGradient(
                            colors: [
                                Color(red: 0.30, green: 0.31, blue: 0.72),
                                Color(red: 0.07, green: 0.07, blue: 0.17),
                            ],
                            center: UnitPoint(x: 0.5, y: 0.28), startRadius: 0, endRadius: 440
                        )
                        .ignoresSafeArea()
                    }
                    .environment(\.colorScheme, .dark)
            }
        case (_, .two(let active, let held)):
            TwoCallsView(context: context, active: active, held: held, waiting: lines.waiting)
        case (_, .consult(let original, let leg)):
            ConsultView(context: context, original: original, leg: leg)
        case (_, .none):
            Color.clear
        }
    }

    @ViewBuilder
    private func sheetContent(_ panel: CallPanel) -> some View {
        switch (panel, presenter.lines.mode) {
        case (.more, .single(let call)), (.more, .two(let call, _)),
            (.more, .consult(_, let call)):
            MoreSheet(presenter: presenter, call: call)
        case (.audio, _):
            AudioSheet(presenter: presenter)
        case (.transfer, .single(let call)), (.transfer, .two(let call, _)):
            TransferSheet(presenter: presenter, call: call)
        default:
            Color.clear
        }
    }

    private static func ms(_ date: Date) -> UInt64 {
        UInt64(max(0, date.timeIntervalSince1970 * 1000))
    }
}

struct SingleCallView: View {
    let context: CallContext
    let call: WireCall
    let waiting: WireCall?

    private var held: Bool { call.media == .held || call.media == .holdPending }
    private var banner: Bool { context.encryption(call) == .notEncrypted }

    var body: some View {
        CallScrollPage { bottom in
            VStack(spacing: 0) {
                CallHeaderBar(
                    title: context.lineTitle(call),
                    leading: (
                        L10n.string("ios.calls.minimise"), { context.presenter.minimised = true }
                    ),
                    trailing: (
                        L10n.string("ios.calls.more"), .more, { context.presenter.panel = .more }
                    ))
                if let waiting {
                    WaitingCard(context: context, call: waiting)
                }
                if banner {
                    InsecureBanner()
                }
                if let request = call.transferRequest {
                    TransferRequestBanner(context: context, request: request)
                }
                CallInfo(context: context, call: call, compact: waiting != nil || banner)
                Spacer(minLength: 16)
                CallControlsGrid(context: context, call: call)
                if held {
                    Button(L10n.string("ios.calls.resume")) {
                        context.presenter.setHeld(call, held: false)
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    .padding(.horizontal, 24)
                    .padding(.top, 20)
                }
                CallEndButton(context: context, call: call)
                    .padding(.top, held ? 16 : 28)
                    .padding(.bottom, bottom)
            }
        }
    }
}

struct TwoCallsView: View {
    let context: CallContext
    let active: WireCall
    let held: WireCall
    let waiting: WireCall?

    var body: some View {
        CallScrollPage { bottom in
            VStack(spacing: 0) {
                CallHeaderBar(
                    title: L10n.string("ios.calls.title_two"),
                    prominent: true,
                    leading: (
                        L10n.string("ios.calls.minimise"), { context.presenter.minimised = true }
                    ),
                    trailing: (
                        L10n.string("ios.calls.more"), .more, { context.presenter.panel = .more }
                    ))
                if let waiting {
                    WaitingCard(context: context, call: waiting)
                }
                Spacer().frame(height: 8)
                CallCard(context: context, call: active, active: true)
                CallCard(context: context, call: held, active: false)
                Spacer(minLength: 16)
                CallControlsGrid(context: context, call: active, twoCalls: true)
                CallEndButton(context: context, call: active)
                    .padding(.top, 28)
                    .padding(.bottom, bottom)
            }
        }
    }
}

struct ConsultView: View {
    let context: CallContext
    let original: WireCall
    let leg: WireCall

    private var party: CallParty { context.party(leg) }
    private var ready: Bool { leg.phase == .established }

    var body: some View {
        CallScrollPage { bottom in
            VStack(spacing: 0) {
                heldBanner
                VStack(spacing: 0) {
                    CallAvatar(initials: party.initials, size: 64)
                    Text(L10n.format("ios.calls.consult.title", party.title))
                        .hailFont(20, weight: .semibold, lineHeight: 1.25)
                        .multilineTextAlignment(.center)
                        .padding(.top, 10)
                        .accessibilityAddTraits(.isHeader)
                    Text(context.statusText(leg))
                        .hailBody()
                        .monospacedDigit()
                        .padding(.top, 4)
                        .accessibilityAddTraits(.updatesFrequently)
                    if context.encryption(leg) == .encrypted {
                        CallPill(
                            kind: .success, symbol: .icon(.lock),
                            text: L10n.string("ios.calls.encrypted")
                        )
                        .padding(.top, 8)
                    }
                    Text(L10n.string("ios.calls.consult.note"))
                        .hailBody()
                        .foregroundStyle(Color(.text2))
                        .multilineTextAlignment(.center)
                        .padding(.top, 8)
                }
                .padding(.horizontal, 24)
                .padding(.top, 20)
                Spacer(minLength: 16)
                CallControlsGrid(context: context, call: leg, limited: true)
                VStack(spacing: 12) {
                    Button(L10n.string("ios.calls.transfer.complete")) {
                        context.presenter.completeTransfer(original)
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(!ready)
                    Button(L10n.string("ios.calls.transfer.cancel")) {
                        context.presenter.cancelConsult(original)
                    }
                    .buttonStyle(SecondaryButtonStyle())
                    Text(
                        L10n.format("ios.calls.transfer.cancel_hint", context.party(original).title)
                    )
                    .hailSecondary()
                    .multilineTextAlignment(.center)
                }
                .padding(.horizontal, 24)
                .padding(.top, 24)
                .padding(.bottom, bottom)
            }
        }
    }

    private var heldBanner: some View {
        HStack(spacing: 8) {
            CallGlyphView(.pause, size: 16)
                .foregroundStyle(Color(.warning))
            Text(L10n.format("ios.calls.transfer.held", context.party(original).title))
                .hailFont(15, weight: .semibold)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .frame(minHeight: 44)
        .background(Color(.warningSoft), in: RoundedRectangle(cornerRadius: 12))
        .padding(.horizontal, 12)
        .padding(.top, 8)
        .accessibilityElement(children: .combine)
    }
}

struct BlindTransferView: View {
    let context: CallContext
    let call: WireCall

    private static let stages: [WireTransferStage] = [.requested, .trying, .ringing]

    private var party: CallParty { context.party(call) }
    private var target: String? { context.presenter.transferTargets[call.id] }

    var body: some View {
        CallScrollPage { bottom in
            VStack(spacing: 0) {
                CallHeaderBar(
                    title: context.lineTitle(call),
                    leading: (
                        L10n.string("ios.calls.minimise"), { context.presenter.minimised = true }
                    ),
                    trailing: nil)
                VStack(spacing: 0) {
                    CallAvatar(initials: party.initials, size: 88)
                    Text(L10n.format("ios.calls.transfer.blind.title", party.title))
                        .hailFont(20, weight: .semibold, lineHeight: 1.25)
                        .multilineTextAlignment(.center)
                        .padding(.top, 12)
                        .accessibilityAddTraits(.isHeader)
                    if let target {
                        Text(L10n.format("ios.calls.transfer.blind.to", target))
                            .hailBody()
                            .foregroundStyle(Color(.text2))
                            .multilineTextAlignment(.center)
                            .padding(.top, 2)
                    }
                    CallPill(
                        kind: .warning, symbol: .glyph(.pause),
                        text: L10n.string("ios.calls.transfer.held_short")
                    )
                    .padding(.top, 12)
                    steps.padding(.top, 16)
                    if let target {
                        Text(L10n.format("ios.calls.transfer.blind.note", target))
                            .hailSecondary()
                            .multilineTextAlignment(.center)
                            .padding(.top, 8)
                    }
                }
                .padding(.horizontal, 24)
                .padding(.top, 16)
                Spacer(minLength: 16)
                CallEndButton(context: context, call: call)
                    .padding(.top, 12)
                    .padding(.bottom, bottom)
            }
        }
    }

    private var steps: some View {
        let current = call.transfer.stage ?? .requested
        let index = Self.stages.firstIndex(of: current) ?? Self.stages.count
        return VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(Self.stages.enumerated()), id: \.offset) { offset, stage in
                HStack(spacing: 10) {
                    IconView(offset < index ? .check : .clock, size: 20)
                        .foregroundStyle(offset < index ? Color(.success) : Color(.accent))
                    Text(L10n.string(Self.text(stage)))
                        .hailBody()
                        .fontWeight(offset == index ? .semibold : .regular)
                    Spacer(minLength: 0)
                }
                .frame(minHeight: 36)
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(offset == index ? .updatesFrequently : [])
            }
        }
        .padding(.horizontal, 12)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private static func text(_ stage: WireTransferStage) -> String {
        switch stage {
        case .requested: "ios.calls.transfer.stage.requested"
        case .trying: "ios.calls.transfer.stage.trying"
        case .ringing, .succeeded, .unknown: "ios.calls.transfer.stage.ringing"
        }
    }
}

struct TransferRequestBanner: View {
    let context: CallContext
    let request: WireTransferRequest

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Banner(kind: .info, title: L10n.string("ios.calls.request.title")) {
                Text(L10n.format("ios.calls.request.body", CallParty.displayNumber(request.target)))
            }
            HStack(spacing: 8) {
                Button(L10n.string("ios.calls.decline")) {
                    context.presenter.rejectTransferRequest(request.id)
                }
                .buttonStyle(SecondaryButtonStyle())
                Button(L10n.string("ios.calls.request.accept")) {
                    context.presenter.acceptTransferRequest(request.id)
                }
                .buttonStyle(PrimaryButtonStyle())
            }
        }
        .padding(.horizontal, 12)
        .padding(.bottom, 8)
    }
}
