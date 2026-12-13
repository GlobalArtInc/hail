import HailModel
import SwiftUI

struct SettingsView: View {
    let state: WireState
    let signOut: () -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var confirmsSignOut = false

    private var organisation: String {
        state.session.server?.name ?? state.session.server?.domain ?? ""
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                Text(L10n.string("ios.settings.title"))
                    .hailTitle()
                    .accessibilityAddTraits(.isHeader)
                    .padding(.bottom, 12)
                if state.session.kind == .signedIn {
                    Button(role: .destructive) {
                        confirmsSignOut = true
                    } label: {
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
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16)
            .padding(.top, 8)
        }
        .background(Color(.bg).ignoresSafeArea())
        .navigationBarTitleDisplayMode(.inline)
        .sheet(isPresented: $confirmsSignOut) {
            SignOutSheet(organisation: organisation) {
                confirmsSignOut = false
                signOut()
            } cancel: {
                confirmsSignOut = false
            }
            .presentationDetents([.height(320), .large])
        }
        .onChange(of: state.session.kind) { previous, current in
            if previous == .signedIn && current != .signedIn {
                dismiss()
            }
        }
    }
}

private struct SignOutSheet: View {
    let organisation: String
    let confirm: () -> Void
    let cancel: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(L10n.format("ios.settings.sign_out.title", organisation))
                .hailFont(20, weight: .semibold, lineHeight: 1.25)
                .accessibilityAddTraits(.isHeader)
                .padding(.bottom, 8)
            Text(L10n.format("ios.settings.sign_out.body", organisation))
                .hailSecondary()
            Spacer(minLength: 16)
            Button(L10n.string("ios.settings.sign_out"), action: confirm)
                .buttonStyle(DangerButtonStyle())
            Button(L10n.string("ios.common.cancel"), action: cancel)
                .buttonStyle(SecondaryButtonStyle())
                .padding(.top, 8)
        }
        .padding(.horizontal, 24)
        .padding(.top, 32)
        .padding(.bottom, 16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Color(.surface).ignoresSafeArea())
    }
}
