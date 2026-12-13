import HailModel

enum AccountConnection: Equatable {
    case edge
    case direct

    static func resolve(_ account: WireAccount) -> AccountConnection? {
        #if DEBUG
            return SettingsMockConnections.connection(of: account.id)
        #else
            return nil
        #endif
    }
}
