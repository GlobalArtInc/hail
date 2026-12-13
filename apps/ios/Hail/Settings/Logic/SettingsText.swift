import Foundation
import HailModel

enum SettingsText {
    static func initials(_ name: String) -> String {
        let letters = name.split(whereSeparator: \.isWhitespace).prefix(2).compactMap(\.first)
        return String(letters).uppercased()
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
