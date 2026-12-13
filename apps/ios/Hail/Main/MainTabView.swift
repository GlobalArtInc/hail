import HailModel
import SwiftUI

struct MainContext {
    let state: WireState
    let callActions: any CallActions
    let openSettings: () -> Void
    let select: (MainTab) -> Void
}

struct MainTabView: View {
    let state: WireState
    let callActions: any CallActions
    let signOut: () -> Void
    @State private var selection: MainTab
    @State private var showsSettings: Bool

    init(
        state: WireState, callActions: any CallActions, initialTab: MainTab,
        opensSettings: Bool, signOut: @escaping () -> Void
    ) {
        self.state = state
        self.callActions = callActions
        self.signOut = signOut
        _selection = State(initialValue: initialTab)
        _showsSettings = State(initialValue: opensSettings)
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                TabView(selection: $selection) {
                    KeypadTab(context: context)
                        .toolbar(.hidden, for: .tabBar)
                        .tag(MainTab.keypad)
                    FavouritesTab(context: context)
                        .toolbar(.hidden, for: .tabBar)
                        .tag(MainTab.favourites)
                    RecentsTab(context: context)
                        .toolbar(.hidden, for: .tabBar)
                        .tag(MainTab.recents)
                    DirectoryTab(context: context)
                        .toolbar(.hidden, for: .tabBar)
                        .tag(MainTab.directory)
                }
                MainTabBar(selection: $selection)
            }
            .toolbar(.hidden, for: .navigationBar)
            .navigationDestination(isPresented: $showsSettings) {
                SettingsView(state: state, signOut: signOut)
            }
            .revokedSheet(state: state)
        }
        .environment(\.sessionRevoked, state.session.revoked)
    }

    private var context: MainContext {
        MainContext(
            state: state,
            callActions: callActions,
            openSettings: { showsSettings = true },
            select: { selection = $0 })
    }
}
