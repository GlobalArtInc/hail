import HailModel
import Testing

private func account(
    _ id: String, kind: WireAccountKind, status: WireAccountStatus = .registered,
    manual: WireManualDetails? = nil
) -> WireAccount {
    WireAccount(
        id: id, kind: kind, label: id, address: "\(id)@example.org", authUser: nil, locked: false,
        status: status, manual: manual)
}

private let details = WireManualDetails(
    displayName: "Ana", username: "ana", authUser: nil, domain: "sip.example.org", port: nil,
    transport: .auto, srtp: .optional)

struct AccountSectionsTests {
    private let accounts = [
        account("org", kind: .provisioned),
        account("mine", kind: .manual, manual: details),
        account("hidden", kind: .manual, status: .offByPolicy),
    ]

    @Test func allowListsPersonalAccountsAndPermitsChanges() {
        let sections = AccountSections(accounts: accounts, policy: .allow)
        #expect(sections.personal.map(\.id) == ["mine"])
        #expect(sections.canAdd && sections.canEdit && sections.canRemove)
    }

    @Test func viewOnlyKeepsRemoveButNotAddOrEdit() {
        let sections = AccountSections(accounts: accounts, policy: .viewOnly)
        #expect(sections.personal.map(\.id) == ["mine"])
        #expect(!sections.canAdd && !sections.canEdit && sections.canRemove)
    }

    @Test func denyAndUnknownHidePersonalAccounts() {
        for policy in [WireManualPolicy.deny, .unknown("later")] {
            let sections = AccountSections(accounts: accounts, policy: policy)
            #expect(sections.personal.isEmpty)
            #expect(!sections.canAdd && !sections.canRemove)
            #expect(sections.organisation.map(\.id) == ["org"])
        }
    }
}

struct AccountDraftTests {
    @Test func createNeedsAddressAndPassword() {
        var draft = AccountDraft()
        #expect(Set(draft.issues(passwordIsEmpty: true)) == [.address, .passwordRequired])
        draft.address = "ana@sip.example.org"
        #expect(draft.issues(passwordIsEmpty: false).isEmpty)
    }

    @Test func addressNeedsExactlyOneAtSignAndNoSpaces() {
        for bad in ["ana", "@sip.example.org", "ana@", "a@b@c", "ana @sip.example.org"] {
            #expect(AccountDraft.split(bad) == nil)
        }
    }

    @Test func portMustBeInRange() {
        var draft = AccountDraft()
        draft.address = "ana@sip.example.org"
        for bad in ["0", "65536", "abc"] {
            draft.port = bad
            #expect(draft.issues(passwordIsEmpty: false) == [.port])
        }
        draft.port = "5061"
        #expect(draft.parsedPort == 5061)
    }

    @Test func editKeepsPasswordUnlessServerChanges() {
        let existing = account("mine", kind: .manual, manual: details)
        var draft = AccountDraft(editing: existing)
        #expect(draft.issues(passwordIsEmpty: true).isEmpty)
        draft.address = "ana@sip.other.example"
        #expect(draft.issues(passwordIsEmpty: true) == [.passwordAgain])
        draft.address = "ana@SIP.example.org"
        draft.port = "5070"
        #expect(draft.issues(passwordIsEmpty: true) == [.passwordAgain])
        #expect(draft.issues(passwordIsEmpty: false).isEmpty)
    }

    @Test func inputOmitsEmptyOptionalsAndKeepsDisplayName() {
        let existing = account("mine", kind: .manual, manual: details)
        var draft = AccountDraft(editing: existing)
        draft.authUser = "  "
        let input = draft.input(password: "")
        #expect(input?.authUser == nil)
        #expect(input?.password == nil)
        #expect(input?.displayName == "Ana")
        #expect(input?.domain == "sip.example.org")
    }

    @Test func refusalsMapByPolicy() {
        let refused = CoreFailure.code(.refused)
        #expect(
            AccountSaveFailure(refused, policy: .allowDomains, domain: "x.example")
                == .domainNotAllowed("x.example"))
        #expect(AccountSaveFailure(refused, policy: .viewOnly, domain: "x") == .personalOff)
        #expect(AccountSaveFailure(refused, policy: .allow, domain: "x") == .generic)
        #expect(
            AccountSaveFailure(.code(.invalidArgument), policy: .allow, domain: "x") == .invalid)
    }
}

struct SettingsTextTests {
    @Test func initialsTakeTwoWords() {
        #expect(SettingsText.initials("Ana Ribeiro") == "AR")
        #expect(SettingsText.initials("madonna") == "M")
        #expect(SettingsText.initials("a b c") == "AB")
    }

    @Test func profileUsesTheNameWhenPresent() {
        let user = WireUser(name: "  Ana Ribeiro ", email: "ana@example.com")
        #expect(SettingsText.displayName(of: user) == "Ana Ribeiro")
        #expect(SettingsText.avatarInitials(of: user) == "AR")
    }

    @Test func profileFallsBackToTheEmailWhenTheNameIsEmpty() {
        let user = WireUser(name: "  ", email: "ana.ribeiro@example.com")
        #expect(SettingsText.displayName(of: user) == "ana.ribeiro@example.com")
        #expect(SettingsText.avatarInitials(of: user) == "A")
    }

    @Test func profileIsEmptyWhenNameAndEmailAreEmpty() {
        let user = WireUser(name: "", email: "")
        #expect(SettingsText.displayName(of: user).isEmpty)
        #expect(SettingsText.avatarInitials(of: user).isEmpty)
    }

    @Test func chunksKeepEveryLineAndStayWithinTheLimit() {
        let text = (1...50).map { "line \($0)" }.joined(separator: "\n")
        let chunks = SettingsText.chunks(text, limit: 40)
        #expect(chunks.joined(separator: "\n") == text)
        #expect(chunks.count > 1)
        #expect(chunks.allSatisfy { $0.count <= 40 })
    }

    @Test func serverHostIsTheAddressDomain() {
        #expect(SettingsText.serverHost(of: account("2001", kind: .provisioned)) == "example.org")
    }
}
