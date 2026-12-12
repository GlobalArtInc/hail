import HailModel
import SwiftUI

struct SettingsView: View {
    let state: WireState
    let signOut: () -> Void

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                Text(L10n.string("ios.settings.title"))
                    .hailTitle()
                    .accessibilityAddTraits(.isHeader)
                    .padding(.bottom, 12)
                if state.session.kind == .signedIn {
                    Button(role: .destructive, action: signOut) {
                        Text(L10n.string("ios.settings.sign_out"))
                            .hailFont(15)
                            .foregroundStyle(Color(.danger))
                            .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
                            .padding(.horizontal, 16)
                            .background(Color(.surface), in: RoundedRectangle(cornerRadius: 12))
                    }
                    .buttonStyle(.plain)
                }
                Text(L10n.format("ios.signin.version", AppVersion.marketing))
                    .hailSecondary()
                    .padding(.top, 16)
                    .padding(.horizontal, 16)
            }
            .padding(.horizontal, 16)
            .padding(.top, 8)
        }
        .background(Color(.bg).ignoresSafeArea())
        .navigationBarTitleDisplayMode(.inline)
    }
}
