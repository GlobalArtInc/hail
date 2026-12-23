import HailModel
import SwiftUI

struct MainContext {
    let state: WireState
    let store: Store
    let callActions: any CallActions
    let lookup: any LookupService
    let settingsShown: Bool
    let openSettings: () -> Void
    let select: (MainTab) -> Void
}

struct MainTabView: View {
    let state: WireState
    let store: Store
    let callActions: any CallActions
    let lookup: any LookupService
    let signOut: () -> Void
    @State private var favourites = Favourites()
    private var owner: [String] {
        guard !state.session.revoked else { return [] }
        if let user = state.user {
            return [state.session.server?.domain ?? "", user.id ?? user.email]
        }
        return state.session.kind == .signedIn ? [] : ["personal"]
    }
    @State private var selection: MainTab
    @State private var settingsPath: [SettingsRoute]
    @State private var microphone = MicrophonePermissionModel.live()

    init(
        state: WireState, store: Store, callActions: any CallActions, lookup: any LookupService,
        initialTab: MainTab, opensSettings: Bool, signOut: @escaping () -> Void
    ) {
        self.state = state
        self.store = store
        self.callActions = callActions
        self.lookup = lookup
        self.signOut = signOut
        _selection = State(initialValue: initialTab)
        _settingsPath = State(initialValue: opensSettings ? SettingsLaunch.path : [])
    }

    var body: some View {
        PermissionGate(model: microphone) {
            tabs.environment(microphone)
        }
    }

    private var tabs: some View {
        NavigationStack(path: $settingsPath) {
            VStack(spacing: 0) {
                ZStack {
                    KeypadTab(context: context, active: selection == .keypad)
                        .tabPage(active: selection == .keypad)
                    FavouritesTab(context: context)
                        .tabPage(active: selection == .favourites)
                    RecentsTab(context: context, active: selection == .recents)
                        .tabPage(active: selection == .recents)
                    DirectoryTab(context: context, active: selection == .directory)
                        .tabPage(active: selection == .directory)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .transaction(value: selection) { $0.animation = nil }
                MainTabBar(selection: $selection)
            }
            .ignoresSafeArea(.keyboard, edges: .bottom)
            .toolbar(.hidden, for: .navigationBar)
            .settingsDestinations(state: state, signOut: signOut)
            .revokedSheet(state: state)
        }
        .environment(\.sessionRevoked, state.session.revoked)
        .environment(favourites)
        .onChange(of: owner, initial: true) { favourites.load(owner: owner) }
        .alert(L10n.string("ios.error.command_failed.title"), isPresented: $favourites.failed) {
            Button(L10n.string("ios.contact.dismiss"), role: .cancel) {}
        }
    }

    private var context: MainContext {
        MainContext(
            state: state,
            store: store,
            callActions: callActions,
            lookup: lookup,
            settingsShown: !settingsPath.isEmpty,
            openSettings: { settingsPath = SettingsLaunch.path },
            select: { selection = $0 })
    }
}
