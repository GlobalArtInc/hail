enum AccountsLaunch: Hashable {
    case list
    case add
}

enum SettingsRoute: Hashable {
    case root
    case accounts(AccountsLaunch)
    case accountDetail(String)
    case privacy
    case about
    case licences
    case network
}

enum SettingsLaunch {
    struct Preset {
        var route: SettingsRoute?
        var confirmsSignOut = false
        var formDraft: AccountDraft?
        var formPassword = ""
        var formAutoSubmit = false
    }

    static var path: [SettingsRoute] {
        if let route = preset.route { return [.root, route] }
        return [.root]
    }

    static var preset: Preset {
        #if DEBUG
            return SettingsMockRoute.preset
        #else
            return Preset()
        #endif
    }
}
