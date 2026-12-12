import HailModel

struct ChallengeForm: Equatable {
    private(set) var key = ""
    var values: [String: String] = [:]

    mutating func align(to challenge: WireChallenge?) {
        let next = Self.key(for: challenge)
        guard next != key else {
            return
        }
        key = next
        values = [:]
    }

    func isComplete(for fields: [WireField]) -> Bool {
        fields.allSatisfy { field in
            !field.required || !(values[field.name] ?? "").isEmpty
        }
    }

    func answers(for fields: [WireField]) -> [String: SecretText] {
        var result: [String: SecretText] = [:]
        for field in fields {
            if let value = values[field.name], !value.isEmpty {
                result[field.name] = SecretText(value)
            }
        }
        return result
    }

    mutating func clearSecrets(for fields: [WireField]) {
        for field in fields where field.kind.isSecretInput {
            values[field.name] = nil
        }
    }

    static func key(for challenge: WireChallenge?) -> String {
        guard let challenge else {
            return ""
        }
        let fields = challenge.fields.map { field in
            let options = (field.options ?? []).map(\.value).joined(separator: ",")
            return "\(field.name):\(field.kind.wireValue):\(options)"
        }
        return ([challenge.stepId] + fields).joined(separator: "|")
    }
}

extension WireFieldKind {
    var isSecretInput: Bool {
        switch self {
        case .secret, .otp: true
        default: false
        }
    }
}
