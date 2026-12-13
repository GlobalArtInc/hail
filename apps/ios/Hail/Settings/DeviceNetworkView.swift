import HailModel
import SwiftUI

struct DeviceNetworkView: View {
    let state: WireState
    @State private var network: NetworkKind?

    private var accounts: [WireAccount] {
        AccountSections(accounts: state.accounts, policy: state.manualPolicy).visible
    }

    var body: some View {
        SettingsScreen(title: L10n.string("ios.settings.network")) {
            SettingsSection(heading: L10n.string("ios.settings.network.device")) {
                ValueRow(
                    label: L10n.string("ios.settings.network.hail"),
                    text: L10n.format(
                        "ios.about.version", AppVersion.marketing, AppInfo.coreVersion)
                )
                SettingsDivider()
                ValueRow(
                    label: L10n.string("ios.settings.network.ios"), text: AppInfo.systemVersion)
            }
            SettingsSection(heading: L10n.string("ios.settings.network.title")) {
                ValueRow(label: L10n.string("ios.settings.network.connection")) {
                    if let network {
                        HStack(spacing: 6) {
                            if let glyph = network.glyph {
                                GlyphView(glyph, size: 16)
                            } else if network == .offline {
                                IconView(.wifiOff, size: 16)
                            }
                            Text(L10n.string(network.titleKey))
                                .hailFont(15, lineHeight: nil)
                        }
                    } else {
                        Text(L10n.string("ios.settings.network.checking"))
                            .hailFont(15, lineHeight: nil)
                    }
                }
            }
            if !accounts.isEmpty {
                SettingsSection(heading: L10n.string("ios.settings.network.registrations")) {
                    ForEach(Array(accounts.enumerated()), id: \.element.id) { index, account in
                        if index > 0 {
                            SettingsDivider()
                        }
                        AccountRow(account: account, showsChevron: false)
                    }
                }
            }
            SettingsSection(
                heading: L10n.string("ios.settings.network.diagnostics"),
                footnote: L10n.string("ios.settings.network.diagnostics.note")
            ) {
                DiagnosticsExportButton()
                    .buttonStyle(SecondaryButtonStyle())
                    .padding(12)
            }
        }
        .task {
            for await kind in NetworkKind.updates() {
                network = kind
            }
        }
    }
}
