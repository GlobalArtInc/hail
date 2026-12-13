public struct KeypadSuggestion: Equatable, Identifiable, Sendable {
    public enum Detail: Equatable, Sendable {
        case directory(extensionNumber: String, department: String?)
        case history(kind: WireHistoryKind, startedAtMs: UInt64)
    }

    public let id: String
    public let title: String
    public let initials: String
    public let target: String
    public let detail: Detail
}

public enum KeypadSuggestions {
    public static let limit = 2

    public static func build(
        digits: String,
        directory: [WireDirectoryEntry],
        history: [WireHistoryEntry]
    ) -> [KeypadSuggestion] {
        var rows: [KeypadSuggestion] = []
        var seen = Set<String>()
        func add(_ row: KeypadSuggestion) {
            guard rows.count < limit, seen.insert(row.target).inserted else {
                return
            }
            rows.append(row)
        }
        if !digits.isEmpty {
            for entry in directory {
                guard let number = entry.extensions.first(where: { $0.hasPrefix(digits) }) else {
                    continue
                }
                add(
                    KeypadSuggestion(
                        id: "directory-\(entry.id)", title: entry.name,
                        initials: initials(of: entry.name), target: number,
                        detail: .directory(
                            extensionNumber: number, department: entry.department)))
            }
        }
        for entry in history {
            let name = entry.displayName ?? ""
            add(
                KeypadSuggestion(
                    id: "history-\(entry.id)", title: name.isEmpty ? entry.peer : name,
                    initials: initials(of: name), target: entry.peer,
                    detail: .history(kind: entry.kind, startedAtMs: entry.startedAtMs)))
        }
        return rows
    }

    public static func initials(of name: String) -> String {
        let letters = name.split(whereSeparator: { $0.isWhitespace }).compactMap { word in
            word.first(where: { $0.isLetter })
        }
        guard !letters.isEmpty else {
            return "#"
        }
        return String(letters.prefix(2)).uppercased()
    }
}
