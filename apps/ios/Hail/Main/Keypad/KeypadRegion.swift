import Foundation
import HailModel
import SwiftUI

struct KeypadRegion: View {
    let banner: KeypadBanner?
    let rows: [KeypadSuggestion]
    let maxRows: Int?
    let loaded: Bool
    let digits: String
    let readinessNote: String?
    let failed: Bool
    let choose: (KeypadSuggestion) -> Void
    let bannerActions: KeypadBannerActions

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if failed {
                Banner(kind: .error, title: L10n.string("ios.error.command_failed.title")) {
                    Text(L10n.string("ios.error.command_failed.body"))
                }
            } else if let banner {
                KeypadBannerView(banner: banner, actions: bannerActions)
            } else if let readinessNote {
                Text(readinessNote)
                    .hailSecondary()
            } else {
                suggestions
            }
        }
        .padding(.horizontal, 16)
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L10n.string("ios.keypad.suggestions"))
    }

    @ViewBuilder
    private var suggestions: some View {
        if !rows.isEmpty {
            Text(L10n.string(digits.isEmpty ? "ios.keypad.recent" : "ios.keypad.matches"))
                .hailFont(14, weight: .semibold)
                .foregroundStyle(Color(.text2))
                .frame(minHeight: 24)
                .accessibilityAddTraits(.isHeader)
            ForEach(maxRows.map { Array(rows.prefix($0)) } ?? rows) { row in
                SuggestionRow(row: row) { choose(row) }
            }
        } else if loaded && !digits.isEmpty {
            Text(L10n.string("ios.keypad.no_matches"))
                .hailSecondary()
        }
    }
}

struct SuggestionRow: View {
    let row: KeypadSuggestion
    let action: () -> Void

    private var title: String {
        guard case .history = row.detail, row.title == row.target else { return row.title }
        return PeerLabel(peer: row.target).number
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 12) {
                Text(verbatim: row.initials)
                    .hailFont(14, weight: .semibold, lineHeight: nil)
                    .foregroundStyle(Color(.accent))
                    .frame(width: 36, height: 36)
                    .background(Color(.accentSoft), in: Circle())
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 0) {
                    Text(verbatim: title)
                        .hailFont(15, weight: .medium, lineHeight: 1.3)
                        .foregroundStyle(Color(.text))
                        .lineLimit(1)
                    Text(subtitle)
                        .hailFont(14, lineHeight: 1.3)
                        .foregroundStyle(Color(.text2))
                        .lineLimit(1)
                }
                Spacer(minLength: 8)
                Image(systemName: "phone.fill")
                    .font(.system(size: 15))
                    .foregroundStyle(Color(.accent))
                    .frame(width: 34, height: 34)
                    .background(Color(.accentSoft), in: Circle())
            }
            .padding(.horizontal, 12)
            .frame(minHeight: 50)
            .background(Color(.surface2), in: RoundedRectangle(cornerRadius: 18))
            .padding(.vertical, 1)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("keypadSuggestion")
        .accessibilityLabel(L10n.format("ios.keypad.suggestion.call", title))
        .accessibilityValue(subtitle)
    }

    private var subtitle: String {
        switch row.detail {
        case .directory(let number, let department):
            let ext = L10n.format("ios.keypad.suggestion.ext", number)
            guard let department, !department.isEmpty else {
                return ext
            }
            return "\(ext) · \(department)"
        case .history(let kind, let startedAtMs):
            return "\(Self.word(kind)) · \(Self.time(startedAtMs))"
        }
    }

    private static func word(_ kind: WireHistoryKind) -> String {
        switch kind {
        case .outgoing: L10n.string("ios.keypad.recent.outgoing")
        case .answered: L10n.string("ios.keypad.recent.incoming")
        case .missed: L10n.string("ios.keypad.recent.missed")
        case .rejected: L10n.string("ios.keypad.recent.declined")
        case .unknown: L10n.string("ios.keypad.recent.call")
        }
    }

    private static func time(_ startedAtMs: UInt64) -> String {
        let date = Date(timeIntervalSince1970: Double(startedAtMs) / 1000)
        if Calendar.current.isDateInToday(date) {
            return date.formatted(date: .omitted, time: .shortened)
        }
        return date.formatted(.dateTime.month(.abbreviated).day())
    }
}
