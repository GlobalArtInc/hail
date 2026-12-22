import Foundation
import HailModel

enum SettingsText {
    static func initials(_ name: String) -> String {
        let letters = name.split(whereSeparator: \.isWhitespace).prefix(2).compactMap(\.first)
        return String(letters).uppercased()
    }

    static func displayName(of user: WireUser) -> String {
        let name = user.name.trimmingCharacters(in: .whitespacesAndNewlines)
        if !name.isEmpty {
            return name
        }
        return user.email.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    static func avatarInitials(of user: WireUser) -> String {
        let fromName = initials(user.name)
        if !fromName.isEmpty {
            return fromName
        }
        let localPart = user.email.split(separator: "@", omittingEmptySubsequences: false).first
        let letter = localPart?.first { $0.isLetter || $0.isNumber }
        return letter.map { String($0).uppercased() } ?? ""
    }

    static func chunks(_ text: String, limit: Int = 4000) -> [String] {
        var result: [String] = []
        var current: [Substring] = []
        var length = 0
        text.enumerateSubstrings(in: text.startIndex..., options: .byLines) { line, _, _, _ in
            let line = line ?? ""
            if !current.isEmpty && length + line.count + 1 > limit {
                result.append(current.joined(separator: "\n"))
                current = []
                length = 0
            }
            current.append(line[...])
            length += line.count + 1
        }
        if !current.isEmpty {
            result.append(current.joined(separator: "\n"))
        }
        return result
    }

    static func serverHost(of account: WireAccount) -> String {
        account.address.split(separator: "@", maxSplits: 1).dropFirst().first.map(String.init) ?? ""
    }
}
