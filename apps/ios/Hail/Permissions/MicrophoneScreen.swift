import SwiftUI

struct MicrophoneScreen: View {
    let model: MicrophonePermissionModel

    var body: some View {
        PermissionPage(background: Color(.surface)) {
            VStack(alignment: .leading, spacing: 0) {
                GlyphView(.mic, size: 32)
                    .foregroundStyle(Color(.accent))
                    .frame(width: 72, height: 72)
                    .background(Color(.accentSoft), in: Circle())
                Text(L10n.string("ios.perm.microphone.title"))
                    .hailTitle()
                    .accessibilityAddTraits(.isHeader)
                    .padding(.top, 16)
                    .padding(.bottom, 8)
                Text(L10n.string("ios.perm.microphone.body"))
                    .hailBody()
                Spacer(minLength: 24)
                Button(L10n.string("ios.signin.continue")) {
                    Task { await model.request() }
                }
                .buttonStyle(PrimaryButtonStyle())
                .disabled(model.requesting)
            }
            .padding(.horizontal, 24)
            .padding(.top, 20)
        }
    }
}
