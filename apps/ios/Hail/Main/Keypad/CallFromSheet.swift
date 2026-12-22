import HailModel
import SwiftUI

struct CallFromSheet: View {
    let accounts: [WireAccount]
    let selectedId: String?
    let choose: (String) -> Void
    @State private var contentHeight: CGFloat = 0

    private var showsPendingNote: Bool {
        accounts.contains { $0.status == .registering }
    }

    private var detents: Set<PresentationDetent> {
        contentHeight > 0 ? [.height(max(contentHeight, Self.minimumHeight)), .large] : [.medium]
    }

    private static let minimumHeight: CGFloat = 160

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                Text(L10n.string("ios.keypad.call_from"))
                    .hailFont(20, weight: .semibold, lineHeight: 1.25)
                    .accessibilityAddTraits(.isHeader)
                    .padding(.bottom, 4)
                Text(L10n.string("ios.keypad.from.hint"))
                    .hailSecondary()
                    .padding(.bottom, 12)
                ForEach(Array(accounts.enumerated()), id: \.element.id) { index, item in
                    if index > 0 {
                        Rectangle().fill(Color(.border)).frame(height: 1)
                    }
                    CallFromRow(account: item, selected: item.id == selectedId) {
                        choose(item.id)
                    }
                }
                if showsPendingNote {
                    Text(L10n.string("ios.keypad.from.pending_note"))
                        .hailSecondary()
                        .padding(.top, 8)
                }
            }
            .padding(.horizontal, 16)
            .padding(.top, 24)
            .padding(.bottom, 16)
            .onGeometryChange(for: CGFloat.self) {
                $0.size.height
            } action: {
                let height = $0.rounded(.up)
                if abs(height - contentHeight) > 1 {
                    contentHeight = height
                }
            }
        }
        .scrollBounceBehavior(.basedOnSize)
        .background(Color(.surface))
        .presentationDetents(detents)
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(16)
        .presentationBackground(Color(.surface))
    }
}

struct CallFromRow: View {
    let account: WireAccount
    let selected: Bool
    let action: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Button(action: action) {
            HStack(spacing: 12) {
                layout {
                    VStack(alignment: .leading, spacing: 0) {
                        Text(verbatim: account.label.isEmpty ? account.lineNumber : account.label)
                            .hailBody()
                            .fontWeight(selected ? .semibold : .regular)
                            .foregroundStyle(Color(.text))
                        if !account.label.isEmpty {
                            Text(verbatim: account.lineNumber)
                                .hailFont(14, design: .monospaced)
                                .foregroundStyle(Color(.text2))
                                .lineLimit(1)
                                .truncationMode(.middle)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    AccountStatusPill(status: account.status)
                }
                if selected {
                    IconView(.check, size: 20)
                        .foregroundStyle(Color(.accent))
                } else {
                    Color.clear.frame(width: 20, height: 20)
                }
            }
            .frame(minHeight: 56)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(account.keypadTitle)
        .accessibilityValue(AccountStatusPill.name(account.status))
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
    }

    private var layout: AnyLayout {
        typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4))
            : AnyLayout(HStackLayout(spacing: 12))
    }
}

struct AccountStatusPill: View {
    let status: WireAccountStatus

    var body: some View {
        HStack(spacing: 4) {
            IconView(icon, size: 14)
            Text(Self.name(status))
                .hailFont(14, weight: .semibold, lineHeight: nil)
        }
        .foregroundStyle(foreground)
        .padding(.horizontal, 8)
        .frame(minHeight: 24)
        .background(background, in: Capsule())
    }

    static func name(_ status: WireAccountStatus) -> String {
        switch status {
        case .registered: L10n.string("ios.keypad.from.registered")
        case .registering: L10n.string("ios.keypad.from.registering")
        case .waitingNetwork: L10n.string("ios.keypad.from.waiting")
        default: L10n.string("ios.keypad.from.failed")
        }
    }

    private var icon: Icon {
        switch status {
        case .registered: .check
        case .registering: .clock
        case .waitingNetwork: .wifiOff
        default: .alert
        }
    }

    private var foreground: Color {
        switch status {
        case .registered: Color(.success)
        case .registering: Color(.accent)
        case .waitingNetwork: Color(.warning)
        default: Color(.danger)
        }
    }

    private var background: Color {
        switch status {
        case .registered: Color(.successSoft)
        case .registering: Color(.accentSoft)
        case .waitingNetwork: Color(.warningSoft)
        default: Color(.dangerSoft)
        }
    }
}
