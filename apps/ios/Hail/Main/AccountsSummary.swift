import HailModel

struct AccountsSummary: Equatable {
    enum Kind: Equatable {
        case empty
        case offline
        case connecting
        case unregistered(Int)
        case registered(Int)
    }

    let kind: Kind

    init(accounts: [WireAccount]) {
        let active = accounts.filter { $0.status != .offByPolicy }
        let failed = active.filter { $0.status == .failed }.count
        let waiting = active.filter { $0.status == .waitingNetwork }.count
        let registering = active.filter { $0.status == .registering }.count
        if active.isEmpty {
            kind = .empty
        } else if waiting == active.count {
            kind = .offline
        } else if failed > 0 {
            kind = .unregistered(failed)
        } else if registering > 0 || waiting > 0 {
            kind = .connecting
        } else {
            kind = .registered(active.count)
        }
    }
}

extension WireAccount {
    var callFromTitle: String {
        let extensionNumber = address.split(separator: "@", maxSplits: 1).first.map(String.init)
        guard let extensionNumber, !extensionNumber.isEmpty else {
            return label
        }
        guard !label.isEmpty else {
            return extensionNumber
        }
        return "\(label) · \(extensionNumber)"
    }
}
