import Foundation

struct PeerLabel: Equatable, Hashable {
    static let extensionMaxLength = 6

    let number: String
    let dialTarget: String
    let isExtension: Bool

    init(peer: String) {
        var text = peer.trimmingCharacters(in: .whitespacesAndNewlines)
        if let open = text.firstIndex(of: "<"), let close = text[open...].firstIndex(of: ">") {
            text = String(text[text.index(after: open)..<close])
        }
        let lowered = text.lowercased()
        var scheme = ""
        for known in ["sips:", "sip:", "tel:"] where lowered.hasPrefix(known) {
            text.removeFirst(known.count)
            scheme = known
            break
        }
        if let semicolon = text.firstIndex(of: ";") {
            text = String(text[..<semicolon])
        }
        let user: String
        if let at = text.firstIndex(of: "@") {
            user = String(text[..<at])
        } else {
            user = text
        }
        let decoded = user.removingPercentEncoding ?? user
        let dialable = !decoded.isEmpty && decoded.allSatisfy { "0123456789+*#".contains($0) }
        if dialable {
            number = decoded
            dialTarget = decoded
            isExtension =
                decoded.count <= Self.extensionMaxLength && decoded.allSatisfy(\.isASCIIDigit)
        } else {
            number = text.isEmpty ? peer : text
            dialTarget = text.isEmpty ? peer : scheme + text
            isExtension = false
        }
    }
}

extension Character {
    fileprivate var isASCIIDigit: Bool {
        isASCII && isNumber
    }
}
