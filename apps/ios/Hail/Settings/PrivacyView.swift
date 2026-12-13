import SwiftUI

struct PrivacyView: View {
    @AppStorage(PreferenceKey.includeCallsInRecents) private var includeInRecents = false
    @Environment(\.settingsActions) private var actions
    @Environment(\.dynamicTypeSize) private var typeSize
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
            SettingsSection(
                heading: L10n.string("ios.privacy.relay"),
                footnote: L10n.string("ios.privacy.relay.note")
            ) {
                relayRow(
                    label: L10n.string("ios.privacy.relay.sees"),
                    text: L10n.string("ios.privacy.relay.sees.body"))
                SettingsDivider()
                relayRow(
                    label: L10n.string("ios.privacy.relay.never"),
                    text: L10n.string("ios.privacy.relay.never.body"))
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

    @ViewBuilder
    private func relayRow(label: String, text: String) -> some View {
        Group {
            if typeSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 2) {
                    Text(label).hailSecondary()
                    Text(text).hailBody()
                }
            } else {
                HStack(alignment: .firstTextBaseline, spacing: 12) {
                    Text(label)
                        .hailSecondary()
                        .frame(width: 80, alignment: .leading)
                    Text(text)
                        .hailBody()
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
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
