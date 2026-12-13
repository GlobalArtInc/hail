import Foundation

enum DirectoryQuery {
    static let minimumLength = 2
    static let maximumLength = 64

    static func normalised(_ text: String) -> String? {
        let visible = text.unicodeScalars.filter { !CharacterSet.controlCharacters.contains($0) }
        var result = String(String.UnicodeScalarView(visible))
        result = result.trimmingCharacters(in: .whitespacesAndNewlines)
        if result.count > maximumLength {
            result = String(result.prefix(maximumLength))
                .trimmingCharacters(in: .whitespacesAndNewlines)
        }
        return result.count >= minimumLength ? result : nil
    }
}

struct MatchSplit: Equatable {
    let before: String
    let match: String
    let after: String

    init(name: String, query: String) {
        let options: String.CompareOptions = [.caseInsensitive, .diacriticInsensitive]
        guard !query.isEmpty, let range = name.range(of: query, options: options) else {
            before = name
            match = ""
            after = ""
            return
        }
        before = String(name[..<range.lowerBound])
        match = String(name[range])
        after = String(name[range.upperBound...])
    }
}
