import HailModel
import SwiftUI

struct UntrustedScreen: View {
    let signIn: WireSignIn
    let model: SignInModel

    private var domain: String { SignInModel.domain(of: signIn) }

    var body: some View {
        VStack(spacing: 0) {
            ScrollingPage(showsFooter: true) {
                VStack(alignment: .leading, spacing: 0) {
                    AppLogo()
                    Text(L10n.string("ios.signin.title"))
                        .hailTitle()
                        .accessibilityAddTraits(.isHeader)
                        .padding(.top, 24)
                        .padding(.bottom, 8)
                    Text(L10n.string("ios.signin.found"))
                        .hailBody()
                        .foregroundStyle(Color(.text2))
                        .padding(.bottom, 24)
                    ServerChip(domain: domain, trusted: false)
                    Banner(kind: .error, title: L10n.format("ios.signin.untrusted.title", domain)) {
                        Text(L10n.string("ios.signin.untrusted.body"))
                    }
                    .padding(.top, 16)
                    Button(L10n.string("ios.signin.try_again")) {
                        model.discover(address: signIn.address)
                    }
                    .buttonStyle(SecondaryButtonStyle())
                    .disabled(signIn.busy)
                    .padding(.top, 20)
                    Button(L10n.string("ios.signin.other_server")) {
                        model.restart()
                    }
                    .buttonStyle(LinkButtonStyle())
                    .padding(.top, 12)
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 24)
                .padding(.top, 40)
            }
        }
        .background(Color(.surface))
    }
}
