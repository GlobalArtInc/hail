import SwiftUI

struct PrivacyView: View {
    @AppStorage(PreferenceKey.includeCallsInRecents) private var includeInRecents = false
    @Environment(\.settingsActions) private var actions
    @State private var confirmsClear = false
    @State private var clearFailed = false
    @State private var cleared = false

    var body: some View {
        SettingsScreen(title: L10n.string("ios.privacy.title")) {
            SettingsSection(
                heading: L10n.string("ios.privacy.history"),
                footnote: L10n.string("ios.privacy.history.note")
            ) {
                Button {
                    clearFailed = false
                    confirmsClear = true
                } label: {
                    SettingsRowLabel(
                        leading: RowGlyph(.trash, tint: Color(.danger)),
                        title: L10n.string("ios.privacy.clear"),
                        showsChevron: false, titleColor: Color(.danger), titleWeight: .semibold)
                }
                .buttonStyle(.plain)
            }
            if cleared {
                Callout(
                    kind: .info, title: L10n.string("ios.privacy.cleared.title"),
                    message: L10n.string("ios.privacy.cleared.body"))
            }
            SettingsSection(
                heading: L10n.string("ios.privacy.recents"),
                footnote: L10n.string("ios.privacy.recents.note")
            ) {
                Toggle(isOn: $includeInRecents) {
                    VStack(alignment: .leading, spacing: 0) {
                        Text(L10n.string("ios.privacy.recents.toggle"))
                            .hailFont(15)
                        Text(
                            L10n.string(
                                includeInRecents ? "ios.settings.dnd.on" : "ios.settings.dnd.off")
                        )
                        .hailSecondary()
                    }
                    .fixedSize(horizontal: false, vertical: true)
                }
                .tint(Color(.accentSolid))
                .padding(.horizontal, 16)
                .frame(minHeight: 60)
            }
        }
        .dismissesWhenRevoked { confirmsClear = false }
        .sheet(isPresented: $confirmsClear) {
            ConfirmationSheet(
                title: L10n.string("ios.privacy.clear.title"),
                message: L10n.string("ios.privacy.clear.body"),
                confirmTitle: L10n.string("ios.privacy.clear.confirm"),
                failed: clearFailed,
                confirm: { Task { await clear() } },
                cancel: { confirmsClear = false })
        }
    }

    private func clear() async {
        do {
            try await actions.clearHistory()
            clearFailed = false
            confirmsClear = false
            cleared = true
        } catch {
            clearFailed = true
        }
    }
}
