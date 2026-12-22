import Foundation
import HailModel

enum KeypadLaunch {
    #if DEBUG
        private static let digitsFlag = "-HailMockDigits"
        private static let callFromFlag = "-HailMockCallFrom"

        static var digits: String {
            MockArguments.value(of: digitsFlag) ?? ""
        }

        static var opensCallFrom: Bool {
            MockArguments.value(of: callFromFlag) == "open"
        }
    #else
        static var digits: String { "" }
        static var opensCallFrom: Bool { false }
    #endif
}

#if DEBUG
    enum KeypadMocks {
        private static let variantFlag = "-HailMockKeypad"

        static func initialState() -> WireState {
            var state = MockState.signedIn(devMode: false)
            guard let variant = MockArguments.value(of: variantFlag) else {
                return state
            }
            switch variant {
            case "call-from":
                state.accounts = state.accounts.map {
                    $0.with(status: .registering, ifID: "acc-personal")
                }
            case "failed":
                state.accounts = state.accounts.map {
                    $0.with(
                        status: .failed,
                        failure: WireRegistrationFailure(
                            reason: .forbidden, status: 403, text: "403 Forbidden"))
                }
            case "offline":
                state.accounts = state.accounts.map { $0.with(status: .waitingNetwork) }
            case "unreachable":
                state.session.reachable = false
            case "update":
                state.accounts = state.accounts.filter { $0.kind == .manual }
                state.signIn.failure = .needsUpdate
                state.signIn.requiredVersion = "1.2.0"
            case "dnd":
                state.doNotDisturb = true
            default:
                preconditionFailure("unknown keypad variant \(variant)")
            }
            return state
        }
    }

    extension WireAccount {
        fileprivate func with(
            status: WireAccountStatus, failure: WireRegistrationFailure? = nil,
            ifID id: String? = nil
        ) -> WireAccount {
            guard id == nil || id == self.id else {
                return self
            }
            var copy = self
            copy.status = status
            copy.registrationFailure = failure
            return copy
        }
    }

    @MainActor
    final class MockMicrophonePermission: MicrophonePermissionProviding {
        private(set) var access: MicrophoneAccess
        private let answer: MicrophoneAccess

        init(access: MicrophoneAccess, answer: MicrophoneAccess) {
            self.access = access
            self.answer = answer
        }

        func request() async -> MicrophoneAccess {
            access = answer
            return answer
        }
    }

    enum PermissionLaunch {
        private static let accessFlag = "-HailMockMicrophone"
        private static let answerFlag = "-HailMockMicrophoneAnswer"
        private static let stepFlag = "-HailMockPermissionStep"
        private static let backendFlag = "-HailBackend"

        @MainActor
        static func model(arguments: [String]) -> MicrophonePermissionModel? {
            let access = MockArguments.value(of: accessFlag, in: arguments)
            guard access != "system" else {
                return nil
            }
            guard access != nil || MockArguments.value(of: backendFlag, in: arguments) == "mock"
            else {
                return nil
            }
            let provider = MockMicrophonePermission(
                access: parse(access ?? "granted"),
                answer: parse(MockArguments.value(of: answerFlag, in: arguments) ?? "granted"))
            let step = MockArguments.value(of: stepFlag, in: arguments).map(parseStep)
            return MicrophonePermissionModel(provider: provider, step: step)
        }

        private static func parse(_ name: String) -> MicrophoneAccess {
            switch name {
            case "granted": .granted
            case "denied": .denied
            case "undetermined": .undetermined
            default: preconditionFailure("unknown microphone state \(name)")
            }
        }

        private static func parseStep(_ name: String) -> MicrophoneFlow.Step {
            switch name {
            case "prompt": .prompt
            case "denied": .denied
            case "finished": .finished
            default: preconditionFailure("unknown permission step \(name)")
            }
        }
    }
#endif
