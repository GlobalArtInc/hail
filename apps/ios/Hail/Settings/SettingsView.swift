import HailModel
import SwiftUI

struct SettingsView: View {
    let state: WireState
    let signOut: () -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @Environment(\.settingsActions) private var actions
    @State private var confirmsSignOut: Bool
    @State private var presetRoute: SettingsRoute?
    @State private var failed = false

    init(state: WireState, signOut: @escaping () -> Void) {
        self.state = state
        self.signOut = signOut
        let preset = SettingsLaunch.preset
        _confirmsSignOut = State(initialValue: preset.confirmsSignOut)
        _presetRoute = State(initialValue: preset.route)
    }

    private var sections: AccountSections {
        AccountSections(accounts: state.accounts, policy: state.manualPolicy)
    }

    private var organisation: String {
        state.session.server?.name ?? state.session.server?.domain ?? ""
    }

    private var isSignedIn: Bool { state.session.kind == .signedIn }

    var body: some View {
        SettingsScreen(title: L10n.string("ios.settings.title")) {
            if failed {
                FailureCallout()
            }
            profile
            SettingsSection {
                NavigationLink(value: SettingsRoute.accounts(.list)) {
                    SettingsRowLabel(
                        leading: RowGlyph(.user), title: L10n.string("ios.settings.accounts"),
                        value: accountsValue)
                }
                .buttonStyle(.plain)
                SettingsDivider()
                dndRow
            }
            SettingsSection {
                NavigationLink(value: SettingsRoute.network) {
                    SettingsRowLabel(
                        leading: RowGlyph(.wifi), title: L10n.string("ios.settings.network"))
                }
                .buttonStyle(.plain)
            }
            SettingsSection {
                NavigationLink(value: SettingsRoute.privacy) {
                    SettingsRowLabel(
                        leading: RowGlyph(.shield), title: L10n.string("ios.settings.privacy"))
                }
                .buttonStyle(.plain)
                SettingsDivider()
                languageRow
                SettingsDivider()
                NavigationLink(value: SettingsRoute.about) {
                    SettingsRowLabel(
                        leading: RowGlyph(.info), title: L10n.string("ios.settings.about"),
                        value: AppVersion.marketing)
                }
                .buttonStyle(.plain)
            }
            if isSignedIn {
                SettingsSignOutRow { confirmsSignOut = true }
            }
        }
        .settingsDestinations(state: state, signOut: signOut)
        .navigationDestination(item: $presetRoute) { route in
            SettingsRouteView(route: route, state: state, signOut: signOut)
        }
        .signOutConfirmation(isPresented: $confirmsSignOut, organisation: organisation) {
            signOut()
        }
        .dismissesWhenRevoked { confirmsSignOut = false }
        .onChange(of: state.session.kind) { previous, current in
            if previous == .signedIn && current != .signedIn {
                dismiss()
            }
        }
    }

    private var accountsValue: String? {
        sections.registeredCount > 0
            ? L10n.plural("ios.settings.accounts.registered", count: sections.registeredCount)
            : nil
    }

    @ViewBuilder
    private var profile: some View {
        if isSignedIn, let user = state.user {
            HStack(spacing: 12) {
                Text(SettingsText.initials(user.name))
                    .hailFont(17, weight: .semibold, lineHeight: nil)
                    .foregroundStyle(Color(.accent))
                    .frame(width: 44, height: 44)
                    .background(Color(.accentSoft), in: Circle())
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 0) {
                    Text(user.name)
                        .hailFont(17, weight: .semibold)
                    MonospacedText(
                        text: L10n.format("ios.settings.signed_in_to", host),
                        segments: [host]
                    )
                    .foregroundStyle(Color(.text2))
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color(.surface), in: RoundedRectangle(cornerRadius: 12))
            .accessibilityElement(children: .combine)
        } else {
            VStack(alignment: .leading, spacing: 0) {
                Text(L10n.string("ios.settings.no_organisation"))
                    .hailFont(15, weight: .semibold)
                Text(L10n.string("ios.settings.no_organisation.body"))
                    .hailSecondary()
            }
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color(.surface), in: RoundedRectangle(cornerRadius: 12))
            .accessibilityElement(children: .combine)
        }
    }

    private var host: String {
        state.session.server?.domain ?? ""
    }

    private var dndRow: some View {
        Toggle(
            isOn: Binding(
                get: { state.doNotDisturb },
                set: { enabled in
                    Task { await setDoNotDisturb(enabled) }
                })
        ) {
            HStack(spacing: 12) {
                RowGlyph(.bellOff)
                VStack(alignment: .leading, spacing: 0) {
                    Text(L10n.string("ios.settings.dnd"))
                        .hailFont(15)
                    Text(
                        L10n.string(
                            state.doNotDisturb ? "ios.settings.dnd.on" : "ios.settings.dnd.off")
                    )
                    .hailSecondary()
                }
                .fixedSize(horizontal: false, vertical: true)
            }
        }
        .tint(Color(.accentSolid))
        .padding(.leading, 16)
        .padding(.trailing, 12)
        .frame(minHeight: 60)
    }

    private var languageRow: some View {
        Button {
            if let url = URL(string: UIApplication.openSettingsURLString) {
                openURL(url)
            }
        } label: {
            SettingsRowLabel(
                leading: RowGlyph(.globe), title: L10n.string("ios.settings.language"),
                subtitle: L10n.string("ios.settings.language.hint"),
                value: languageName, showsChevron: false)
        }
        .buttonStyle(.plain)
    }

    private var languageName: String {
        let code = Locale.current.language.languageCode?.identifier ?? "en"
        return Locale.current.localizedString(forLanguageCode: code)?.localizedCapitalized ?? code
    }

    private func setDoNotDisturb(_ enabled: Bool) async {
        do {
            try await actions.setDoNotDisturb(enabled)
            failed = false
        } catch {
            failed = true
        }
    }
}

struct SettingsSignOutRow: View {
    let action: () -> Void

    var body: some View {
        Button(role: .destructive, action: action) {
            Text(L10n.string("ios.settings.sign_out.row"))
                .hailFont(15, weight: .semibold)
                .foregroundStyle(Color(.danger))
                .frame(maxWidth: .infinity, minHeight: 48)
                .background(Color(.surface), in: RoundedRectangle(cornerRadius: 12))
        }
        .buttonStyle(.plain)
    }
}

struct SettingsRouteView: View {
    let route: SettingsRoute
    let state: WireState
    let signOut: () -> Void

    var body: some View {
        switch route {
        case .accounts(let launch):
            AccountsView(state: state, launch: launch, signOut: signOut)
        case .accountDetail(let id):
            AccountDetailView(state: state, accountId: id)
        case .privacy:
            PrivacyView()
        case .about:
            AboutView()
        case .licences:
            LicencesView()
        case .network:
            DeviceNetworkView(state: state)
        }
    }
}

extension View {
    func settingsDestinations(state: WireState, signOut: @escaping () -> Void) -> some View {
        navigationDestination(for: SettingsRoute.self) { route in
            SettingsRouteView(route: route, state: state, signOut: signOut)
        }
    }
}
