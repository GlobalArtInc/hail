import HailModel

enum DialAccounts {
    static func candidates(_ accounts: [WireAccount]) -> [WireAccount] {
        accounts.filter { $0.status != .offByPolicy }
    }

    static func pick(
        accounts: [WireAccount], chosenId: String? = nil, preferredId: String? = nil,
        rememberedId: String? = nil
    ) -> WireAccount? {
        let usable = candidates(accounts)
        if let chosenId, let match = usable.first(where: { $0.id == chosenId }) {
            return match
        }
        if let preferredId {
            return usable.first(where: { $0.id == preferredId })
        }
        if let rememberedId, let match = usable.first(where: { $0.id == rememberedId }) {
            return match
        }
        return usable.first(where: { $0.status == .registered }) ?? usable.first
    }
}

enum CallBack: Equatable {
    case ready(WireAccount)
    case notRegistered(WireAccount)
    case removed

    static func resolve(accountId: String, accounts: [WireAccount]) -> CallBack {
        guard let account = accounts.first(where: { $0.id == accountId }) else {
            return .removed
        }
        return account.status == .registered ? .ready(account) : .notRegistered(account)
    }

    var account: WireAccount? {
        switch self {
        case .ready(let account), .notRegistered(let account): account
        case .removed: nil
        }
    }

    var canCall: Bool {
        if case .ready = self {
            return true
        }
        return false
    }
}
