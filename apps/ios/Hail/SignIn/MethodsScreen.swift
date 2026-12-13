import HailModel
import SwiftUI

struct MethodsScreen: View {
    let signIn: WireSignIn
    let model: SignInModel

    private var domain: String { SignInModel.domain(of: signIn) }

    var body: some View {
        ScrollingPage {
            VStack(alignment: .leading, spacing: 0) {
                ServerChip(domain: domain, encrypted: !model.plainHTTP)
                Text(L10n.format("ios.signin.org", signIn.organisation ?? domain))
                    .hailTitle()
                    .accessibilityAddTraits(.isHeader)
                    .padding(.top, 16)
                    .padding(.bottom, 16)
                VStack(spacing: 12) {
                    ForEach(signIn.methods.filter { $0.kind != .unsupported }) { method in
                        Button(method.label) {
                            model.choose(method)
                        }
                        .buttonStyle(SecondaryButtonStyle())
                        .disabled(signIn.busy)
                    }
                }
                Button(L10n.string("ios.signin.other_server")) {
                    model.restart()
                }
                .buttonStyle(LinkButtonStyle())
                .padding(.top, 12)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 24)
            .padding(.top, 12)
        }
        .background(Color(.surface))
    }
}
