import Testing

@testable import HailModel

struct AccountTitleTests {
    private func account(label: String, address: String) -> WireAccount {
        WireAccount(
            id: "a", kind: .provisioned, label: label, address: address, authUser: nil,
            locked: true, status: .registered, manual: nil)
    }

    @Test(arguments: [
        ("Sales line", "2001@pbx.example.com", "Sales line · 2001"),
        ("Lab 1001", "sip:1001@localhost", "Lab 1001 · 1001"),
        ("Lab", "SIPS:1001@localhost", "Lab · 1001"),
        ("Lab", "sip:1001", "Lab · 1001"),
        ("", "sip:1001@localhost", "1001"),
        ("Lab", "sip:@localhost", "Lab"),
        ("Lab", "", "Lab"),
    ])
    func title(label: String, address: String, expected: String) {
        #expect(account(label: label, address: address).callFromTitle == expected)
    }
}
