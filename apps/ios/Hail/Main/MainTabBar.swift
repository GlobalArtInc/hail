import SwiftUI

enum MainTab: Hashable, CaseIterable {
    case keypad
    case favourites
    case recents
    case directory

    var icon: Icon {
        switch self {
        case .keypad: .keypad
        case .favourites: .star
        case .recents: .clock
        case .directory: .users
        }
    }

    var titleKey: String {
        switch self {
        case .keypad: "ios.tab.keypad"
        case .favourites: "ios.tab.favourites"
        case .recents: "ios.tab.recents"
        case .directory: "ios.tab.directory"
        }
    }
}

struct MainTabBar: View {
    @Binding var selection: MainTab

    var body: some View {
        HStack(spacing: 0) {
            ForEach(MainTab.allCases, id: \.self) { tab in
                Button {
                    withTransaction(Transaction(animation: nil)) {
                        selection = tab
                    }
                } label: {
                    item(tab)
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selection == tab ? .isSelected : [])
            }
        }
        .padding(4)
        .background(Color(.surface2), in: Capsule())
        .padding(.horizontal, 10)
        .padding(.vertical, 4)
        .background(Color(.surface), ignoresSafeAreaEdges: .bottom)
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isTabBar)
        .accessibilityLabel(L10n.string("ios.tab.sections"))
    }

    private func item(_ tab: MainTab) -> some View {
        let selected = selection == tab
        return VStack(spacing: 0) {
            IconView(tab.icon, size: 22)
                .frame(width: 56, height: 28)

            Text(L10n.string(tab.titleKey))
                .hailFont(12, weight: selected ? .semibold : .regular)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
        }
        .foregroundStyle(selected ? Color(.accent) : Color(.text2))
        .padding(.top, 8)
        .padding(.bottom, 4)
        .frame(maxWidth: .infinity)
        .background {
            if selected {
                Capsule().fill(Color(.surface)).shadow(color: .black.opacity(0.08), radius: 4, y: 2)
            }
        }
        .contentShape(Rectangle())
    }
}
