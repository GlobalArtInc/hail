import Testing

@testable import HailModel

struct ServerAddressTests {
    @Test(arguments: [
        ("http://127.0.0.1:8080", true),
        ("  HTTP://localhost", true),
        ("https://hail.example.com", false),
        ("hail.example.com", false),
        ("ana@example.com", false),
        ("", false),
    ])
    func plainHTTP(text: String, expected: Bool) {
        #expect(ServerAddress.isPlainHTTP(text) == expected)
    }
}
