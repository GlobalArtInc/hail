import HailModel

enum PersonalAccess: Equatable {
    case editable
    case removeOnly
    case hidden

    init(policy: WireManualPolicy) {
        switch policy {
        case .allow, .allowDomains: self = .editable
        case .viewOnly: self = .removeOnly
        case .deny, .unknown: self = .hidden
        }
    }
}

struct AccountSections: Equatable {
    let organisation: [WireAccount]
    let personal: [WireAccount]
    let access: PersonalAccess
    let restrictsDomains: Bool

    init(accounts: [WireAccount], policy: WireManualPolicy) {
        access = PersonalAccess(policy: policy)
        restrictsDomains = policy == .allowDomains
        organisation = accounts.filter { $0.kind == .provisioned }
        personal =
            access == .hidden
            ? []
            : accounts.filter { $0.kind == .manual && $0.status != .offByPolicy }
    }

    var visible: [WireAccount] { organisation + personal }

    var canAdd: Bool { access == .editable }
    var canEdit: Bool { access == .editable }
    var canRemove: Bool { access != .hidden }

    var registeredCount: Int {
        visible.filter { $0.status == .registered }.count
    }
}
