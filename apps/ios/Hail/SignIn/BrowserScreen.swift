import HailModel
import SwiftUI

struct BrowserScreen: View {
    let signIn: WireSignIn
    let model: SignInModel

    private var domain: String { SignInModel.domain(of: signIn) }

    var body: some View {
        ScrollingPage {
            VStack(alignment: .leading, spacing: 0) {
                ServerChip(domain: domain, encrypted: !model.plainHTTP)
                Text(L10n.string("ios.signin.browser.title"))
                    .hailTitle()
                    .accessibilityAddTraits(.isHeader)
                    .padding(.top, 16)
                    .padding(.bottom, 8)
                Text(L10n.format("ios.signin.browser.body", domain))
                    .hailBody()
                    .foregroundStyle(Color(.text2))
                Text(L10n.format("ios.signin.browser.check", domain))
                    .hailSecondary()
                    .padding(.top, 8)
                Button(L10n.string("ios.signin.cancel")) {
                    model.cancel()
                }
                .buttonStyle(SecondaryButtonStyle())
                .padding(.top, 20)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 24)
            .padding(.top, 12)
        }
        .background(Color(.surface))
    }
}
