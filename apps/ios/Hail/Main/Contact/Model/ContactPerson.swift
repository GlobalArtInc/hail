import HailModel

struct ContactNumber: Codable, Equatable, Hashable, Identifiable {
    enum Kind: Codable, Equatable, Hashable {
        case phoneExtension
        case number
    }

    let kind: Kind
    let value: String
    let dialTarget: String

    var id: String { "\(kind)-\(value)" }
}

struct ContactPerson: Codable, Equatable, Hashable {
    let name: String
    let hasName: Bool
    let department: String?
    let numbers: [ContactNumber]
    let email: String?
    let fromDirectory: Bool
    let preferredAccountId: String?
    let userId: String?
    let avatar: String?

    init(directory entry: WireDirectoryEntry) {
        name = entry.name
        hasName = true
        department = Self.cleaned(entry.department)
        numbers = entry.extensions.map {
            ContactNumber(kind: .phoneExtension, value: $0, dialTarget: $0)
        }
        email = Self.cleaned(entry.email)
        fromDirectory = true
        preferredAccountId = nil
        userId = entry.id
        avatar = entry.avatar
    }

    init(peer: PeerLabel, displayName: String?, accountId: String?) {
        let shown = Self.cleaned(displayName)
        name = shown ?? peer.number
        hasName = shown != nil
        department = nil
        numbers = [
            ContactNumber(
                kind: peer.isExtension ? .phoneExtension : .number, value: peer.number,
                dialTarget: peer.dialTarget)
        ]
        email = nil
        fromDirectory = false
        preferredAccountId = accountId
        userId = nil
        avatar = nil
    }

    private static func cleaned(_ text: String?) -> String? {
        guard let trimmed = text?.trimmingCharacters(in: .whitespacesAndNewlines),
            !trimmed.isEmpty
        else {
            return nil
        }
        return trimmed
    }
}
