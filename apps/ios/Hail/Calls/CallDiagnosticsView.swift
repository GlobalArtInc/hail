import HailModel
import SwiftUI

struct DiagnosticsView: View {
    let context: CallContext
    let call: WireCall

    @Environment(\.dynamicTypeSize) private var typeSize

    private var stats: WireCallStats? { context.stats(call) }

    var body: some View {
        VStack(spacing: 0) {
            header
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    Text(L10n.format("ios.calls.diagnostics.with", context.party(call).title))
                        .hailSecondary()
                    section(L10n.string("ios.calls.diagnostics.audio"), audioRows)
                    section(L10n.string("ios.calls.diagnostics.connection"), connectionRows)
                    DiagnosticsExportButton()
                        .buttonStyle(SecondaryButtonStyle())
                    Text(L10n.string("ios.calls.diagnostics.note"))
                        .hailSecondary()
                        .padding(.horizontal, 16)
                }
                .padding(.horizontal, 16)
                .padding(.bottom, 24)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color(.bg).ignoresSafeArea())
    }

    private var header: some View {
        ZStack {
            Text(L10n.string("ios.calls.diagnostics.title"))
                .hailFont(17, weight: .semibold)
                .lineLimit(1)
                .minimumScaleFactor(0.7)
                .padding(.horizontal, 96)
                .accessibilityAddTraits(.isHeader)
            Button {
                context.presenter.panel = nil
            } label: {
                HStack(spacing: 2) {
                    IconView(.chevronLeft)
                    Text(L10n.string("ios.calls.diagnostics.back"))
                        .hailFont(15)
                }
                .foregroundStyle(Color(.accent))
                .frame(minHeight: 44)
                .padding(.trailing, 8)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 8)
        .frame(minHeight: 44)
    }

    private var audioRows: [DiagnosticsRow] {
        let notReported = L10n.string("ios.calls.diagnostics.not_reported")
        return [
            DiagnosticsRow(
                title: L10n.string("ios.calls.diagnostics.codec"), value: stats?.codec,
                mono: true, fallback: notReported),
            DiagnosticsRow(
                title: L10n.string("ios.calls.diagnostics.loss"),
                value: stats?.lossPercent.map {
                    L10n.format("ios.calls.diagnostics.percent", Self.number($0))
                },
                fallback: notReported),
            DiagnosticsRow(
                title: L10n.string("ios.calls.diagnostics.jitter"),
                value: stats?.jitterMs.map {
                    L10n.format("ios.calls.diagnostics.ms", Self.number($0))
                },
                fallback: notReported),
            DiagnosticsRow(
                title: L10n.string("ios.calls.diagnostics.rtt"),
                value: stats?.roundTripMs.map {
                    L10n.format("ios.calls.diagnostics.ms", Self.number($0))
                },
                fallback: notReported),
            DiagnosticsRow(
                title: L10n.string("ios.calls.diagnostics.mos"),
                value: context.qualityText(call), fallback: notReported),
        ]
    }

    private var connectionRows: [DiagnosticsRow] {
        let notReported = L10n.string("ios.calls.diagnostics.not_reported")
        return [
            DiagnosticsRow(
                title: L10n.string("ios.calls.diagnostics.path"),
                value: Self.path(stats?.mediaPath),
                fallback: notReported),
            DiagnosticsRow(
                title: L10n.string("ios.calls.diagnostics.setup"),
                value: Self.signalling(stats?.signalling), fallback: notReported),
            DiagnosticsRow(
                title: L10n.string("ios.calls.diagnostics.encryption"),
                value: Self.encryption(stats?.mediaEncryption), fallback: notReported),
        ]
    }

    private func section(_ title: String, _ rows: [DiagnosticsRow]) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title)
                .hailFont(14, weight: .semibold)
                .foregroundStyle(Color(.text2))
                .padding(.horizontal, 16)
                .accessibilityAddTraits(.isHeader)
            VStack(spacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                    if index > 0 {
                        Divider().overlay(Color(.border))
                    }
                    rowView(row)
                }
            }
            .background(Color(.surface), in: RoundedRectangle(cornerRadius: 12))
        }
    }

    private func rowView(_ row: DiagnosticsRow) -> some View {
        let layout =
            typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2))
            : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 12))
        return layout {
            Text(row.title)
                .hailSecondary()
            if let value = row.value {
                Text(value)
                    .hailFont(row.mono ? 14 : 15, design: row.mono ? .monospaced : .default)
                    .monospacedDigit()
                    .multilineTextAlignment(.trailing)
                    .frame(
                        maxWidth: .infinity,
                        alignment: typeSize.isAccessibilitySize ? .leading : .trailing)
            } else {
                Text(row.fallback)
                    .hailBody()
                    .foregroundStyle(Color(.text2))
                    .multilineTextAlignment(.trailing)
                    .frame(
                        maxWidth: .infinity,
                        alignment: typeSize.isAccessibilitySize ? .leading : .trailing)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .frame(minHeight: 48)
        .accessibilityElement(children: .combine)
    }

    private static func number(_ value: Double) -> String {
        value.formatted(.number.precision(.fractionLength(0...1)))
    }

    private static func path(_ path: WireMediaPath?) -> String? {
        switch path {
        case .direct: L10n.string("ios.calls.diagnostics.path.direct")
        case .relayed: L10n.string("ios.calls.diagnostics.path.relay")
        default: nil
        }
    }

    private static func signalling(_ value: WireSignalling?) -> String? {
        switch value {
        case .tls: L10n.string("ios.calls.diagnostics.setup.tls")
        case .unencrypted: L10n.string("ios.calls.diagnostics.setup.none")
        default: nil
        }
    }

    private static func encryption(_ value: WireMediaEncryption?) -> String? {
        switch value {
        case .dtlsSrtp: L10n.string("ios.calls.diagnostics.encryption.dtls")
        case .sdesSrtp: L10n.string("ios.calls.diagnostics.encryption.sdes")
        case .unencrypted: L10n.string("ios.calls.diagnostics.encryption.none")
        default: nil
        }
    }
}

struct DiagnosticsRow {
    let title: String
    let value: String?
    var mono = false
    let fallback: String
}
