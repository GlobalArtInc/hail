import HailModel

struct KeypadInput: Equatable {
    static let maxLength = 32

    private(set) var digits = ""

    var isEmpty: Bool { digits.isEmpty }

    mutating func append(_ symbol: String) {
        guard digits.count + symbol.count <= Self.maxLength else {
            return
        }
        digits += symbol
    }

    mutating func deleteLast() {
        digits = String(digits.dropLast())
    }

    mutating func clear() {
        digits = ""
    }
}

struct KeypadKey: Identifiable {
    let digit: String
    let letters: String
    let altSymbol: String?

    var id: String { digit }

    static let all: [KeypadKey] = [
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

enum CallReadiness: Equatable {
    case ready
    case noNumber
    case noAccount
    case accountRegistering(String)
    case accountUnavailable

    init(input: KeypadInput, account: WireAccount?) {
        guard let account else {
            self = .noAccount
            return
        }
        switch account.status {
        case .registered:
            self = input.isEmpty ? .noNumber : .ready
        case .registering:
            self = .accountRegistering(account.label)
        default:
            self = .accountUnavailable
        }
    }

    var canCall: Bool { self == .ready }
}
