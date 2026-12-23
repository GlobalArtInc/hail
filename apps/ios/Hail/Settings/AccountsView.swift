import HailModel
import SwiftUI

enum AccountFormRoute: Identifiable, Equatable {
    case add
    case edit(WireAccount)

    var id: String {
        switch self {
        case .add: "add"
        case .edit(let account): "edit-\(account.id)"
        }
    }
}

struct AccountsView: View {
    let state: WireState
    let signOut: () -> Void
    @Environment(\.settingsActions) private var actions
    @AppStorage(PreferenceKey.callFromAccountId) private var line: String?
    @State private var form: AccountFormRoute?
    @State private var confirmsSignOut = false
    @State private var removing: WireAccount?
    @State private var removalFailed = false

    init(state: WireState, launch: AccountsLaunch, signOut: @escaping () -> Void) {
        self.state = state
        self.signOut = signOut
        _form = State(initialValue: launch == .add ? .add : nil)
    }

    private var sections: AccountSections {
        AccountSections(accounts: state.accounts, policy: state.manualPolicy)
    }

    private var organisation: String {
        state.session.server?.name ?? state.session.server?.domain ?? ""
    }

    private var isSignedIn: Bool { state.session.kind == .signedIn }

    var body: some View {
        SettingsScreen(title: L10n.string("ios.accounts.title")) {
            if removalFailed {
                FailureCallout()
            }
            if !isSignedIn {
                Callout(
                    kind: .info, title: L10n.string("ios.accounts.no_organisation.title"),
                    message: L10n.string("ios.accounts.no_organisation.body"))
            }
            if let selected = DialAccounts.pick(accounts: state.accounts, chosenId: line) {
                SettingsSection(heading: L10n.string("ios.keypad.call_from")) {
                    Menu {
                        ForEach(DialAccounts.candidates(state.accounts)) { item in
                            Button {
                                line = item.id
                            } label: {
                                if item.id == selected.id {
                                    Label(item.callFromTitle, systemImage: "checkmark")
                                } else {
                                    Text(item.callFromTitle)
                                }
                            }
                        }
                    } label: {
                        HStack {
                            Text(selected.callFromTitle).hailFont(16, weight: .semibold)
                            Spacer()
                            StatusBadge(status: selected.status)
                            IconView(.chevronDown, size: 16)
                        }.padding(16)
                    }
                }
            }
            if !sections.organisation.isEmpty {
                organisationSection
            }
            if sections.access == .hidden {
                if isSignedIn {
                    Callout(
                        kind: .info, leading: RowGlyph(.lock),
                        title: L10n.string("ios.accounts.denied.title"),
                        message: organisation.isEmpty
                            ? L10n.string("ios.accounts.denied.body_plain")
                            : L10n.format("ios.accounts.denied.body", organisation))
                }
            } else {
                personalSection
            }
            if isSignedIn {
                signedInCard
            }
        }
        .sheet(item: $form) { route in
            AccountFormView(route: route, state: state)
        }
        .signOutConfirmation(isPresented: $confirmsSignOut, organisation: organisation) {
            signOut()
        }
        .dismissesWhenRevoked {
            form = nil
            removing = nil
            confirmsSignOut = false
        }
        .sheet(item: $removing) { account in
            ConfirmationSheet(
                title: L10n.format("ios.accounts.remove.title", account.label),
                message: L10n.string("ios.accounts.remove.body"),
                confirmTitle: L10n.string("ios.accounts.remove"),
                failed: removalFailed,
                confirm: { Task { await remove(account) } },
                cancel: { removing = nil })
        }
    }

    private var organisationSection: some View {
        SettingsSection(
            heading: organisation.isEmpty
                ? L10n.string("ios.accounts.from_org_plain")
                : L10n.format("ios.accounts.from_org", organisation),
            lockedHeading: true,
            footnote: L10n.string("ios.accounts.managed_hint")
        ) {
            ForEach(Array(sections.organisation.enumerated()), id: \.element.id) { index, account in
                if index > 0 {
                    SettingsDivider()
                }
                NavigationLink(value: SettingsRoute.accountDetail(account.id)) {
                    AccountRow(account: account, showsChevron: true)
                }
                .buttonStyle(.plain)
            }
        }
    }

    private var personalSection: some View {
        SettingsSection(
            heading: L10n.string("ios.accounts.personal"),
            footnote: personalFootnote
        ) {
            ForEach(Array(sections.personal.enumerated()), id: \.element.id) { index, account in
                if index > 0 {
                    SettingsDivider()
                }
                personalRow(account)
            }
            if sections.canAdd {
                if !sections.personal.isEmpty {
                    SettingsDivider()
                }
                Button {
                    form = .add
                } label: {
                    SettingsRowLabel(
                        leading: RowGlyph(.plus), title: L10n.string("ios.accounts.add"),
                        showsChevron: false)
                }
                .buttonStyle(.plain)
            } else {
                SettingsDivider()
                Button {
                } label: {
                    SettingsRowLabel(
                        leading: RowGlyph(.plus), title: L10n.string("ios.accounts.add"),
                        showsChevron: false, titleColor: Color(.textDisabled)
                    )
                    .opacity(0.6)
                }
                .buttonStyle(.plain)
                .disabled(true)
                .accessibilityHint(L10n.string("ios.accounts.view_only"))
            }
        }
    }

    private var personalFootnote: String {
        switch sections.access {
        case .editable:
            sections.restrictsDomains
                ? L10n.string("ios.accounts.domains_note") : L10n.string("ios.accounts.rings_note")
        case .removeOnly: L10n.string("ios.accounts.view_only")
        case .hidden: ""
        }
    }

    @ViewBuilder
    private func personalRow(_ account: WireAccount) -> some View {
        switch sections.access {
        case .editable:
            Button {
                form = .edit(account)
            } label: {
                AccountRow(account: account, showsChevron: true)
            }
            .buttonStyle(.plain)
        case .removeOnly:
            AccountRow(account: account, showsChevron: false)
            SettingsDivider()
            Button(role: .destructive) {
                removalFailed = false
                removing = account
            } label: {
                Text(L10n.string("ios.accounts.remove"))
                    .hailFont(15, weight: .semibold)
                    .foregroundStyle(Color(.danger))
                    .frame(maxWidth: .infinity, minHeight: 48)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(L10n.format("ios.accounts.remove_named", account.label))
        case .hidden:
            EmptyView()
        }
    }

    private var signedInCard: some View {
        VStack(spacing: 0) {
            MonospacedText(
                text: signedInText,
                segments: [state.session.server?.domain, state.user?.email]
                    .compactMap { $0 }
            )
            .foregroundStyle(Color(.text2))
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, alignment: .leading)
            SettingsDivider()
            SettingsSignOutRow { confirmsSignOut = true }
        }
        .background(Color(.surface), in: RoundedRectangle(cornerRadius: 12))
        .clipShape(RoundedRectangle(cornerRadius: 12))
    }

    private var signedInText: String {
        let host = state.session.server?.domain ?? ""
        guard let email = state.user?.email else {
            return L10n.format("ios.accounts.signed_in_server", host)
        }
        return L10n.format("ios.accounts.signed_in", host, email)
    }

    private func remove(_ account: WireAccount) async {
        do {
            try await actions.deleteAccount(id: account.id)
            removalFailed = false
            removing = nil
        } catch {
            removalFailed = true
        }
    }
}

struct AccountRow: View {
    let account: WireAccount
    let showsChevron: Bool
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        ViewThatFits(in: .horizontal) {
            SettingsRowLabel(
                title: account.label, subtitle: account.address, monospacedSubtitle: true,
                keepsSubtitleOnOneLine: true, showsChevron: showsChevron
            ) {
                StatusBadge(status: account.status)
            }
            VStack(alignment: .leading, spacing: 4) {
                SettingsRowLabel(
                    title: account.label, subtitle: breakable(account.address),
                    monospacedSubtitle: true,
                    showsChevron: showsChevron && !typeSize.isAccessibilitySize)
                StatusBadge(status: account.status)
                    .padding(.horizontal, 16)
                    .padding(.bottom, 8)
            }
        }
        .accessibilityElement(children: .combine)
    }

    private func breakable(_ address: String) -> String {
        address.replacingOccurrences(of: "@", with: "@\u{200B}")
            .replacingOccurrences(of: ".", with: ".\u{200B}")
    }
}
