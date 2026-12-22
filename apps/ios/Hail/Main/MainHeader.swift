import HailModel
import SwiftUI

struct StatusPill: View {
    let summary: AccountsSummary

    var body: some View {
        HStack(spacing: 6) {
            IconView(icon, size: 16)
            Text(text)
                .hailFont(14, weight: .semibold)
                .lineLimit(1)
                .minimumScaleFactor(0.7)
        }
        .foregroundStyle(foreground)
        .padding(.leading, 8)
        .padding(.trailing, 10)
        .frame(minHeight: 28)
        .background(background, in: RoundedRectangle(cornerRadius: 14))
    }

    private var icon: Icon {
        switch summary.kind {
        case .empty: .info
        case .updateRequired: .warning
        case .offline: .wifiOff
        case .connecting: .clock
        case .unregistered: .warning
        case .registered: .check
        }
    }

    private var text: String {
        switch summary.kind {
        case .empty: L10n.string("ios.header.no_accounts")
        case .updateRequired: L10n.string("ios.header.update_required")
        case .offline: L10n.string("ios.header.offline")
        case .connecting: L10n.string("ios.header.connecting")
        case .unregistered(let count):
            L10n.plural("ios.header.unregistered", count: count)
        case .registered(let count):
            L10n.plural("ios.header.accounts_registered", count: count)
        }
    }

    private var background: Color {
        switch summary.kind {
        case .empty, .offline: Color(.surface2)
        case .connecting: Color(.accentSoft)
        case .updateRequired: Color(.warningSoft)
        case .unregistered: Color(.dangerSoft)
        case .registered: Color(.successSoft)
        }
    }

    private var foreground: Color {
        switch summary.kind {
        case .empty, .offline: Color(.text2)
        case .connecting: Color(.accent)
        case .updateRequired: Color(.warning)
        case .unregistered: Color(.danger)
        case .registered: Color(.success)
        }
    }
}

struct MainHeader: View {
    let accounts: [WireAccount]
    var updateRequired = false
    let openSettings: () -> Void

    var body: some View {
        HStack(spacing: 0) {
            Button(action: openSettings) {
                StatusPill(
                    summary: AccountsSummary(accounts: accounts, updateRequired: updateRequired)
                )
                .frame(minHeight: 44)
            }
            .buttonStyle(.plain)
            Spacer(minLength: 8)
            Button(action: openSettings) {
                IconView(.sliders)
                    .foregroundStyle(Color(.accent))
                    .frame(width: 44, height: 44)
            }
            .accessibilityLabel(L10n.string("ios.header.settings"))
        }
        .padding(.leading, 16)
        .padding(.trailing, 4)
        .frame(height: 44)
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
    }
}

struct LargeTitle: View {
    let text: String
    var trailing: String?
    var onTrailing: () -> Void = {}

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(text)
                .hailTitle()
                .accessibilityAddTraits(.isHeader)
            Spacer(minLength: 8)
            if let trailing {
                Button(trailing, action: onTrailing)
                    .hailFont(15, weight: .semibold)
                    .foregroundStyle(Color(.accent))
                    .frame(minHeight: 44)
            }
        }
        .padding(.horizontal, 16)
        .padding(.bottom, 12)
    }
}
