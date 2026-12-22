import HailModel
import SwiftUI

struct AccountDetailView: View {
    let state: WireState
    let accountId: String

    private var account: WireAccount? {
        state.accounts.first { $0.id == accountId }
    }

    private var organisation: String {
        state.session.server?.name ?? state.session.server?.domain ?? ""
    }

    var body: some View {
        if let account {
            detail(account)
        } else {
            SettingsScreen(title: L10n.string("ios.settings.accounts")) {
                Callout(
                    kind: .warning, title: L10n.string("ios.accounts.gone.title"),
                    message: L10n.string("ios.accounts.gone.body"))
            }
        }
    }

    private func detail(_ account: WireAccount) -> some View {
        let connection = AccountConnection.resolve(account)
        return ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                managedChip
                SettingsSection {
                    ValueRow(label: L10n.string("ios.accounts.sip_address")) {
                        Text(account.address)
                            .font(.system(size: 14, design: .monospaced))
                    }
                    if let authUser = account.authUser {
                        SettingsDivider()
                        ValueRow(label: L10n.string("ios.accounts.auth_user")) {
                            Text(authUser)
                                .font(.system(size: 14, design: .monospaced))
                        }
                    }
                    SettingsDivider()
                    ValueRow(label: L10n.string("ios.accounts.server")) {
                        Text(SettingsText.serverHost(of: account))
                            .font(.system(size: 14, design: .monospaced))
                    }
                    SettingsDivider()
                    ValueRow(label: L10n.string("ios.accounts.status")) {
                        StatusBadge(status: account.status)
                    }
                    if account.status == .failed, let failure = account.registrationFailure {
                        SettingsDivider()
                        failureNote(failure)
                    }
                    if let connection {
                        SettingsDivider()
                        ValueRow(
                            label: L10n.string("ios.accounts.connection"),
                            text: connection == .edge
                                ? L10n.format("ios.accounts.connection.edge", organisation)
                                : L10n.string("ios.accounts.connection.direct"))
                    }
                }
                Text(L10n.string("ios.accounts.managed_hint"))
                    .hailSecondary()
                    .padding(.horizontal, 16)
                    .padding(.top, -14)
                    .fixedSize(horizontal: false, vertical: true)
                notes(connection)
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 34)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .scrollBounceBehavior(.basedOnSize)
        .background(Color(.bg).ignoresSafeArea())
        .navigationTitle(account.label)
        .navigationBarTitleDisplayMode(.inline)
    }

    private func failureNote(_ failure: WireRegistrationFailure) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L10n.string(RegistrationFailureText.bodyKey(failure)))
                .hailSecondary()
                .fixedSize(horizontal: false, vertical: true)
            if let reply = failure.text {
                Text(L10n.format("ios.accounts.failure.reply", reply))
                    .font(.system(size: 14, design: .monospaced))
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    private var managedChip: some View {
        HStack(spacing: 6) {
            IconView(.lock, size: 16)
            Text(
                organisation.isEmpty
                    ? L10n.string("ios.accounts.managed_plain")
                    : L10n.format("ios.accounts.managed", organisation)
            )
            .hailFont(14, weight: .semibold, lineHeight: nil)
            .fixedSize(horizontal: false, vertical: true)
        }
        .foregroundStyle(Color(.text2))
        .padding(.horizontal, 12)
        .frame(minHeight: 32)
        .background(Color(.surface2), in: Capsule())
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private func notes(_ connection: AccountConnection?) -> some View {
        switch connection {
        case .edge:
            Callout(
                kind: .info, leading: RowGlyph(.shield),
                title: L10n.string("ios.accounts.edge.title"),
                message: L10n.string("ios.accounts.edge.body"))
        case .direct:
            Callout(
                kind: .warning, title: L10n.string("ios.accounts.direct.open.title"),
                message: organisation.isEmpty
                    ? L10n.string("ios.accounts.direct.open.body_plain")
                    : L10n.format("ios.accounts.direct.open.body", organisation))
            Callout(
                kind: .warning, leading: RowGlyph(.lock, tint: Color(.warning)),
                title: L10n.string("ios.accounts.direct.password.title"),
                message: L10n.string("ios.accounts.direct.password.body"))
        case nil:
            EmptyView()
        }
    }
}
