import SwiftUI

struct AboutView: View {
    var body: some View {
        SettingsScreen(title: L10n.string("ios.about.title")) {
            VStack(spacing: 4) {
                AppLogo()
                    .padding(.bottom, 8)
                Text(L10n.string("ios.about.name"))
                    .hailFont(24, weight: .semibold, lineHeight: 1.25)
                    .accessibilityAddTraits(.isHeader)
                Text(L10n.format("ios.about.version", AppVersion.marketing, AppInfo.coreVersion))
                    .hailSecondary()
                    .multilineTextAlignment(.center)
            }
            .padding(.vertical, 24)
            .padding(.horizontal, 16)
            .frame(maxWidth: .infinity)
            .background(Color(.surface), in: RoundedRectangle(cornerRadius: 12))
            .accessibilityElement(children: .combine)
            Text(L10n.string("ios.about.updates"))
                .hailSecondary()
                .padding(.horizontal, 16)
                .padding(.top, -14)
            SettingsSection(footnote: L10n.string("ios.about.licence")) {
                NavigationLink(value: SettingsRoute.licences) {
                    SettingsRowLabel(title: L10n.string("ios.about.licences"))
                }
                .buttonStyle(.plain)
            }
        }
    }
}
