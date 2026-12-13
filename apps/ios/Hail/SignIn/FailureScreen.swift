import HailModel
import SwiftUI

struct FailureScreen: View {
    let signIn: WireSignIn
    let model: SignInModel

    private var domain: String { SignInModel.domain(of: signIn) }

    private var copy: (title: String, body: String) {
        switch signIn.failure {
        case .rejected:
            (
                L10n.string("ios.signin.failure.rejected.title"),
                L10n.string("ios.signin.failure.rejected.body")
            )
        case .timedOut:
            (
                L10n.string("ios.signin.failure.timed_out.title"),
                L10n.string("ios.signin.failure.timed_out.body")
            )
        case .needsUpdate:
            (
                L10n.string("ios.signin.failure.needs_update.title"),
                L10n.string("ios.signin.failure.needs_update.body")
            )
        default:
            (
                L10n.string("ios.signin.failure.unavailable.title"),
                L10n.string("ios.signin.failure.unavailable.body")
            )
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            ScrollingPage {
                VStack(spacing: 0) {
                    ServerChip(domain: domain, encrypted: !model.plainHTTP)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Spacer(minLength: 16)
                    VStack(spacing: 8) {
                        IconView(.alert)
                            .foregroundStyle(Color(.danger))
                            .frame(width: 56, height: 56)
                            .background(Color(.dangerSoft), in: Circle())
                        Text(copy.title)
                            .hailFont(20, weight: .semibold, lineHeight: 1.25)
                            .multilineTextAlignment(.center)
                            .accessibilityAddTraits(.isHeader)
                            .padding(.top, 4)
                        Text(copy.body)
                            .hailBody()
                            .foregroundStyle(Color(.text2))
                            .multilineTextAlignment(.center)
                        Text(L10n.string("ios.signin.nothing_saved"))
                            .hailSecondary()
                            .multilineTextAlignment(.center)
                    }
                    Spacer(minLength: 16)
                    Button(L10n.string("ios.signin.try_again")) {
                        model.retryMethod(of: signIn)
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(signIn.busy)
                    Button(L10n.string("ios.signin.other_server")) {
                        model.restart()
                    }
                    .buttonStyle(LinkButtonStyle())
                    .padding(.top, 8)
                }
                .padding(.horizontal, 24)
                .padding(.top, 12)
            }
        }
        .background(Color(.surface))
    }
}
