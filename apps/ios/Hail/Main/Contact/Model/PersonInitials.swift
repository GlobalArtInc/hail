enum PersonInitials {
    static func of(_ name: String) -> String {
        let words = name.split(whereSeparator: \.isWhitespace)
        guard let first = words.first?.first(where: \.isLetter) else {
            return ""
        }
        guard words.count > 1, let last = words.last?.first(where: \.isLetter) else {
            return String(first).uppercased()
        }
        return (String(first) + String(last)).uppercased()
    }
}
