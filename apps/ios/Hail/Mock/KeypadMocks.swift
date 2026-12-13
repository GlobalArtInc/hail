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
    enum MockArguments {
        static func value(
            of flag: String, in arguments: [String] = ProcessInfo.processInfo.arguments
        ) -> String? {
            guard let index = arguments.firstIndex(of: flag), index + 1 < arguments.count else {
                return nil
            }
            return arguments[index + 1]
        }
    }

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

        static func history(search: String?) throws(CoreFailure) -> JSONValue {
            let entries = historyEntries().filter { entry in
                guard let search, !search.isEmpty else {
                    return true
                }
                return entry.peer.hasPrefix(search)
            }
            return try encode(WireHistoryPage(entries: entries, nextCursor: nil))
        }

        static func directory(text: String) throws(CoreFailure) -> JSONValue {
            let needle = text.lowercased()
            let entries = people.filter { person in
                person.name.lowercased().contains(needle)
                    || person.extensions.contains { $0.hasPrefix(needle) }
            }
            let page = WireDirectoryPage(entries: entries, nextCursor: nil)
            guard case .object(var object) = try encode(page) else {
                throw CoreFailure.invalidResponse
            }
            object["status"] = .string("ok")
            return .object(object)
        }

        private static func encode(_ value: some Encodable) throws(CoreFailure) -> JSONValue {
            do {
                return try JSONValue(encoding: value)
            } catch {
                throw CoreFailure.invalidResponse
            }
        }

        private static let people = [
            WireDirectoryEntry(
                id: "d1", name: "Sales queue", extensions: ["2000"], email: nil,
                department: "Shared line", source: "directory"),
            WireDirectoryEntry(
                id: "d2", name: "Priya Nair", extensions: ["2002"], email: nil,
                department: "Sales", source: "directory"),
            WireDirectoryEntry(
                id: "d3", name: "Hana Kobayashi", extensions: ["2014"], email: nil,
                department: "Sales", source: "directory"),
            WireDirectoryEntry(
                id: "d4", name: "Marcus Chen", extensions: ["3012"], email: nil,
                department: "Support", source: "directory"),
            WireDirectoryEntry(
                id: "d5", name: "Helena Weiss", extensions: ["4410"], email: nil,
                department: "Finance", source: "directory"),
        ]

        private static func historyEntries() -> [WireHistoryEntry] {
            [
                entry("h1", .answered, "3012", "Marcus Chen", hour: 10, minute: 2),
                entry("h2", .missed, "+1 555 0142", nil, hour: 9, minute: 47),
                entry("h3", .outgoing, "2002", "Priya Nair", hour: 9, minute: 10),
            ]
        }

        private static func entry(
            _ id: String, _ kind: WireHistoryKind, _ peer: String, _ name: String?, hour: Int,
            minute: Int
        ) -> WireHistoryEntry {
            let day = Calendar.current.date(
                bySettingHour: hour, minute: minute, second: 0, of: Date())
            let millis = UInt64((day ?? Date()).timeIntervalSince1970 * 1000)
            return WireHistoryEntry(
                id: id, kind: kind, peer: peer, displayName: name, accountId: "acc-sales-line",
                startedAtMs: millis, durationMs: 0, connected: kind != .missed, reason: "",
                sipStatus: nil)
        }
    }

    extension WireAccount {
        fileprivate func with(status: WireAccountStatus, ifID id: String? = nil) -> WireAccount {
            guard id == nil || id == self.id else {
                return self
            }
            var copy = self
            copy.status = status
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
