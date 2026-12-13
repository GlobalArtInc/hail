import Foundation

public enum DialTarget {
    public static let maxLength = 32
    public static let maxTargetBytes = 256

    private static let symbols = Set("0123456789*#+")
    private static let separators = Set(" -.()")
    private static let schemes = ["sip:", "sips:", "tel:", "callto:"]

    public static func accepts(_ text: String) -> Bool {
        guard text.allSatisfy({ symbols.contains($0) }) else {
            return false
        }
        let leadingPlus = text.first == "+"
        let body = leadingPlus ? text.dropFirst() : text[...]
        if body.contains("+") || body.count > maxLength {
            return false
        }
        return !leadingPlus || !body.contains(where: { $0 == "*" || $0 == "#" })
    }

    public static func acceptedByCore(_ target: String) -> Bool {
        guard target.utf8.count <= maxTargetBytes,
            !target.unicodeScalars.contains(where: { $0.properties.generalCategory == .control })
        else {
            return false
        }
        let trimmed = target.trimmingCharacters(in: .whitespacesAndNewlines)
        let lowered = trimmed.lowercased()
        if schemes.contains(where: { lowered.hasPrefix($0) }) {
            return true
        }
        let leadingPlus = trimmed.first == "+"
        let body = trimmed.dropFirst(leadingPlus ? 1 : 0).filter { !separators.contains($0) }
        return !body.isEmpty && !body.contains("+") && accepts((leadingPlus ? "+" : "") + body)
    }
}
