public struct KeypadInput: Equatable, Sendable {
    public static let maxLength = DialTarget.maxLength

    public private(set) var digits = ""

    public init() {}

    public var isEmpty: Bool { digits.isEmpty }

    public mutating func append(_ symbol: String) {
        guard DialTarget.accepts(digits + symbol) else {
            return
        }
        digits += symbol
    }

    public mutating func appendAlternate(_ symbol: String, fallback digit: String) {
        let before = digits
        append(symbol)
        if digits == before {
            append(digit)
        }
    }

    public mutating func deleteLast() {
        digits = String(digits.dropLast())
    }

    public mutating func clear() {
        digits = ""
    }

    public mutating func replace(with text: String) {
        guard DialTarget.accepts(text) else {
            return
        }
        digits = text
    }
}

public struct KeypadKey: Identifiable, Sendable {
    public let digit: String
    public let letters: String
    public let altSymbol: String?

    public var id: String { digit }

    public static let all: [KeypadKey] = [
        KeypadKey(digit: "1", letters: "", altSymbol: nil),
        KeypadKey(digit: "2", letters: "ABC", altSymbol: nil),
        KeypadKey(digit: "3", letters: "DEF", altSymbol: nil),
        KeypadKey(digit: "4", letters: "GHI", altSymbol: nil),
        KeypadKey(digit: "5", letters: "JKL", altSymbol: nil),
        KeypadKey(digit: "6", letters: "MNO", altSymbol: nil),
        KeypadKey(digit: "7", letters: "PQRS", altSymbol: nil),
        KeypadKey(digit: "8", letters: "TUV", altSymbol: nil),
        KeypadKey(digit: "9", letters: "WXYZ", altSymbol: nil),
        KeypadKey(digit: "*", letters: "", altSymbol: nil),
        KeypadKey(digit: "0", letters: "+", altSymbol: "+"),
        KeypadKey(digit: "#", letters: "", altSymbol: nil),
    ]
}

public enum CallReadiness: Equatable, Sendable {
    case ready
    case noNumber
    case noAccount
    case accountRegistering(String)
    case offline
    case accountUnavailable

    public init(input: KeypadInput, account: WireAccount?) {
        guard let account else {
            self = .noAccount
            return
        }
        switch account.status {
        case .registered:
            self = input.isEmpty ? .noNumber : .ready
        case .registering:
            self = .accountRegistering(account.label)
        case .waitingNetwork:
            self = .offline
        default:
            self = .accountUnavailable
        }
    }

    public var canCall: Bool { self == .ready }
}
