import Foundation
import HailModel

enum AccountDraftIssue: Equatable {
    case address
    case port
    case passwordRequired
    case passwordAgain
}

enum AccountSaveFailure: Equatable {
    case invalid
    case domainNotAllowed(String)
    case personalOff
    case generic

    init(_ failure: CoreFailure, policy: WireManualPolicy, domain: String) {
        switch failure {
        case .code(.invalidArgument):
            self = .invalid
        case .code(.refused), .code(.forbidden):
            switch policy {
            case .allowDomains: self = .domainNotAllowed(domain)
            case .allow: self = .generic
            case .deny, .viewOnly, .unknown: self = .personalOff
            }
        default:
            self = .generic
        }
    }
}

struct AccountDraft: Equatable {
    var label = ""
    var address = ""
    var authUser = ""
    var port = ""
    var transport = WireTransport.auto
    var srtp = WireSrtp.optional
    private(set) var original: WireManualDetails?

    init() {}

    init(editing account: WireAccount) {
        label = account.label
        original = account.manual
        if let manual = account.manual {
            address = "\(manual.username)@\(manual.domain)"
            authUser = manual.authUser ?? ""
            port = manual.port.map(String.init) ?? ""
            transport = manual.transport
            srtp = manual.srtp
        }
    }

    var isEditing: Bool { original != nil }

    var domain: String {
        Self.split(address)?.domain ?? ""
    }

    var parsedPort: UInt16? {
        let trimmed = port.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty else {
            return nil
        }
        return UInt16(trimmed).flatMap { $0 == 0 ? nil : $0 }
    }

    var serverChanged: Bool {
        guard let original, let parts = Self.split(address) else {
            return false
        }
        return original.domain != parts.domain.lowercased() || original.port != parsedPort
    }

    func issues(passwordIsEmpty: Bool) -> [AccountDraftIssue] {
        var found: [AccountDraftIssue] = []
        if Self.split(address) == nil {
            found.append(.address)
        }
        if !port.trimmingCharacters(in: .whitespaces).isEmpty && parsedPort == nil {
            found.append(.port)
        }
        if passwordIsEmpty {
            if !isEditing {
                found.append(.passwordRequired)
            } else if serverChanged {
                found.append(.passwordAgain)
            }
        }
        return found
    }

    func input(password: String) -> ManualInput? {
        guard let parts = Self.split(address) else {
            return nil
        }
        return ManualInput(
            label: Self.clean(label),
            displayName: original?.displayName,
            username: parts.user,
            authUser: Self.clean(authUser),
            domain: parts.domain,
            port: parsedPort,
            transport: transport,
            srtp: srtp,
            password: password.isEmpty ? nil : SecretText(password))
    }

    static func split(_ address: String) -> (user: String, domain: String)? {
        let parts = address.trimmingCharacters(in: .whitespaces).split(
            separator: "@", omittingEmptySubsequences: false)
        guard parts.count == 2, !parts[0].isEmpty, !parts[1].isEmpty else {
            return nil
        }
        let text = parts.map(String.init)
        guard !text.contains(where: { $0.contains(where: \.isWhitespace) }) else {
            return nil
        }
        return (text[0], text[1])
    }

    private static func clean(_ text: String) -> String? {
        let trimmed = text.trimmingCharacters(in: .whitespaces)
        return trimmed.isEmpty ? nil : trimmed
    }
}
