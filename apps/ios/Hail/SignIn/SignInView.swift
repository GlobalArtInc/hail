import HailModel
import SwiftUI

struct SignInView: View {
    let state: WireState
    let model: SignInModel
    let finishSetup: () -> Void

    var body: some View {
        screen
            .task(id: state.signIn) {
                model.adopt(state.signIn)
                model.chooseSingleMethod(of: state.signIn)
            }
    }

    @ViewBuilder
    private var screen: some View {
        let signIn = state.signIn
        switch signIn.step {
        case .address:
            AddressScreen(signIn: signIn, mode: .idle, model: model)
        case .resolving:
            AddressScreen(signIn: signIn, mode: .resolving, model: model)
        case .failed:
            failed(signIn)
        case .methods:
            if signIn.failure != nil {
                FailureScreen(signIn: signIn, model: model)
            } else {
                MethodsScreen(signIn: signIn, model: model)
            }
        case .challenge:
            if signIn.challenge == nil || signIn.failure != nil {
                FailureScreen(signIn: signIn, model: model)
            } else {
                PasswordScreen(signIn: signIn, model: model)
            }
        case .browser:
            BrowserScreen(signIn: signIn, model: model)
        case .provisioning:
            SetupScreen(state: state, encrypted: !model.plainHTTP, finish: finishSetup)
        case .unknown:
            FailureScreen(signIn: signIn, model: model)
        }
    }

    @ViewBuilder
    private func failed(_ signIn: WireSignIn) -> some View {
        switch signIn.failure {
        case .notFound:
            AddressScreen(signIn: signIn, mode: .notFound, model: model)
        case .offline:
            AddressScreen(signIn: signIn, mode: .offline, model: model)
        case .tls:
            UntrustedScreen(signIn: signIn, model: model)
        default:
            FailureScreen(signIn: signIn, model: model)
        }
    }
}
