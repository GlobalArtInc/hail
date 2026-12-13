import HailModel
import Observation

@MainActor
@Observable
final class SignInModel {
    var address = ""
    var form = ChallengeForm()
    private(set) var actionFailed = false

    @ObservationIgnored private let store: Store

    init(store: Store) {
        self.store = store
    }

    static func domain(of signIn: WireSignIn) -> String {
        if let domain = signIn.domain, !domain.isEmpty {
            return domain
        }
        let typed = signIn.address.trimmingCharacters(in: .whitespaces)
        return typed.split(separator: "@").last.map(String.init) ?? typed
    }

    func adopt(_ signIn: WireSignIn) {
        if address.isEmpty {
            address = signIn.address
        }
    }

    func discover(address: String? = nil) {
        let text = (address ?? self.address).trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else {
            return
        }
        run(.signinDiscover(address: text))
    }

    func cancel() {
        run(.signinCancel)
    }

    func restart() {
        run(.signinRestart)
    }

    func skip() {
        run(.signinSkip)
    }

    func choose(_ method: WireMethod) {
        run(.signinChooseMethod(methodId: method.id))
    }

    func chooseSingleMethod(of signIn: WireSignIn) {
        guard signIn.step == .methods, signIn.failure == nil, !signIn.busy else {
            return
        }
        let usable = signIn.methods.filter { $0.kind != .unsupported }
        guard usable.count == 1, let method = usable.first else {
            return
        }
        choose(method)
    }

    func retryMethod(of signIn: WireSignIn) {
        let usable = signIn.methods.filter { $0.kind != .unsupported }
        if let method = usable.first {
            choose(method)
        } else {
            restart()
        }
    }

    func submit(_ challenge: WireChallenge) {
        guard form.isComplete(for: challenge.fields) else {
            return
        }
        let answers = form.answers(for: challenge.fields)
        form.clearSecrets(for: challenge.fields)
        run(.signinAnswer(stepId: challenge.stepId, values: answers))
    }

    func signOut() {
        run(.sessionSignOut)
    }

    func dismissFailure() {
        actionFailed = false
    }

    private func run(_ request: Request) {
        actionFailed = false
        Task {
            await perform(request)
        }
    }

    private func perform(_ request: Request) async {
        do {
            _ = try await store.execute(request)
        } catch {
            switch error {
            case .code(.busy), .code(.refused), .code(.cancelled):
                break
            default:
                actionFailed = true
            }
        }
    }
}
