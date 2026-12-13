import SwiftUI

struct RecentsTab: View {
    private enum Filter: CaseIterable {
        case all
        case missed

        var titleKey: String {
            switch self {
            case .all: "ios.recents.filter.all"
            case .missed: "ios.recents.filter.missed"
            }
        }
    }

    let context: MainContext
    @State private var filter = Filter.all

    var body: some View {
        VStack(spacing: 0) {
            MainHeader(accounts: context.state.accounts, openSettings: context.openSettings)
            LargeTitle(text: L10n.string("ios.tab.recents"))
            segments
            switch filter {
            case .all:
                EmptyState(
                    icon: .clock,
                    title: L10n.string("ios.recents.empty.title"),
                    message: L10n.string("ios.recents.empty.body"),
                    actionTitle: L10n.string("ios.recents.empty.action")
                ) {
                    context.select(.keypad)
                }
            case .missed:
                EmptyState(
                    icon: .clock,
                    title: L10n.string("ios.recents.missed.title"),
                    message: L10n.string("ios.recents.missed.body"))
            }
        }
        .background(Color(.surface))
    }

    private var segments: some View {
        HStack(spacing: 0) {
            ForEach(Filter.allCases, id: \.self) { item in
                let selected = filter == item
                Button {
                    filter = item
                } label: {
                    Text(L10n.string(item.titleKey))
                        .hailFont(15, weight: selected ? .semibold : .regular)
                        .foregroundStyle(selected ? Color(.text) : Color(.text2))
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .background {
                            if selected {
                                RoundedRectangle(cornerRadius: 8)
                                    .fill(Color(.surface))
                                    .shadow(color: .black.opacity(0.15), radius: 1, y: 1)
                            }
                        }
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
        .padding(2)
        .background(Color(.surface2), in: RoundedRectangle(cornerRadius: 10))
        .padding(.horizontal, 16)
        .padding(.bottom, 8)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L10n.string("ios.recents.filter"))
    }
}
