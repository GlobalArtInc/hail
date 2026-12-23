import HailModel
import SwiftUI

struct RecentsRowView: View {
    let row: HistoryRow
    let callBack: CallBack
    let call: () -> Void
    let details: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize

    private var missed: Bool { row.kind == .missed }

    var body: some View {
        HStack(spacing: 0) {
            Button(action: call) {
                callContent
            }
            .buttonStyle(.plain)
            .disabled(!callBack.canCall)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(spokenLabel)
            .accessibilityHint(L10n.string("ios.recents.call_back.hint"))
            .accessibilityAddTraits(.isButton)
            Button(action: details) {
                IconView(.info)
                    .foregroundStyle(Color(.accent))
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .padding(.trailing, 4)
            .accessibilityLabel(L10n.format("ios.recents.details", row.title))
        }
        .padding(.leading, 16)
        .frame(minHeight: 68)
        .overlay(alignment: .top) {
            Rectangle().fill(Color(.border)).frame(height: 1)
        }
    }

    private var callContent: some View {
        HStack(alignment: .center, spacing: 8) {
            if !typeSize.isAccessibilitySize {
                PersonAvatar(
                    name: row.displayName ?? "", hasName: row.displayName != nil, diameter: 42,
                    fontSize: 15)
            }
            VStack(alignment: .leading, spacing: 0) {
                Text(verbatim: row.title)
                    .hailFont(16, weight: missed ? .semibold : .medium)
                    .foregroundStyle(missed ? Color(.danger) : Color(.text))
                    .multilineTextAlignment(.leading)
                HStack(alignment: .firstTextBaseline, spacing: 4) {
                    GlyphView(row.kind.isIncoming ? .arrowIn : .arrowOut, size: 16)
                        .alignmentGuide(.firstTextBaseline) { $0[.bottom] - 3 }
                    Text(detailLine)
                        .hailFont(14)
                        .foregroundStyle(Color(.text2))
                        .multilineTextAlignment(.leading)
                }
                .foregroundStyle(Color(.text2))
                if typeSize.isAccessibilitySize {
                    timeColumn(alignment: .leading)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if !typeSize.isAccessibilitySize {
                timeColumn(alignment: .trailing)
            }
        }
        .padding(.vertical, 4)
        .padding(.trailing, 4)
        .frame(minHeight: 56)
        .contentShape(Rectangle())
        .opacity(callBack.canCall ? 1 : 0.6)
    }

    private func timeColumn(alignment: HorizontalAlignment) -> some View {
        VStack(alignment: alignment, spacing: 0) {
            Text(verbatim: row.time)
                .hailFont(14)
            if let duration = row.duration {
                Text(verbatim: duration)
                    .hailFont(14)
                    .foregroundStyle(Color(.text2))
            }
        }
        .monospacedDigit()
        .foregroundStyle(Color(.text))
    }

    private var kindText: String {
        switch row.kind {
        case .incoming: L10n.string("ios.recents.kind.incoming")
        case .missed: L10n.string("ios.recents.kind.missed")
        case .declined: L10n.string("ios.recents.kind.declined")
        case .outgoing: L10n.string("ios.recents.kind.outgoing")
        case .noAnswer: L10n.string("ios.recents.kind.no_answer")
        case .other: L10n.string("ios.recents.kind.other")
        }
    }

    private var accountText: String {
        switch callBack {
        case .ready(let account): account.label
        case .notRegistered(let account):
            L10n.format("ios.recents.account_inactive", account.label)
        case .removed: L10n.string("ios.recents.account_removed")
        }
    }

    private var detailLine: String {
        var parts = [kindText]
        if let peer = row.numberLine {
            parts.append(
                peer.isExtension ? L10n.format("ios.contact.ext", peer.number) : peer.number)
        }
        parts.append(accountText)
        return parts.joined(separator: " · ")
    }

    private var spokenLabel: String {
        if let duration = row.duration {
            return L10n.format(
                "ios.recents.row.label_duration", row.title, detailLine, row.time, duration)
        }
        return L10n.format("ios.recents.row.label", row.title, detailLine, row.time)
    }
}
