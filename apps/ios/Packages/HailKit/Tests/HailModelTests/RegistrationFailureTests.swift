import Foundation
import Testing

@testable import HailModel

struct RegistrationFailureTests {
    private func decode(_ failure: String?) throws -> WireAccount {
        let tail = failure.map { #","registrationFailure":\#($0)"# } ?? ""
        let json = """
            {"id":"a","kind":"provisioned","label":"Sales","address":"sip:1@pbx.example",\
            "authUser":null,"locked":true,"status":"failed","manual":null\(tail)}
            """
        return try JSONDecoder().decode(WireAccount.self, from: Data(json.utf8))
    }

    @Test
    func anAccountWithoutTheFieldHasNoFailure() throws {
        #expect(try decode(nil).registrationFailure == nil)
        #expect(try decode("null").registrationFailure == nil)
    }

    @Test
    func anAccountCarriesTheReasonAndTheServerReply() throws {
        let failure = try decode(#"{"reason":"forbidden","status":403,"text":"403 Forbidden"}"#)
            .registrationFailure
        #expect(
            failure
                == WireRegistrationFailure(reason: .forbidden, status: 403, text: "403 Forbidden"))
    }

    @Test
    func anUnknownReasonIsKeptAsUnknown() throws {
        let failure = try decode(#"{"reason":"teapot","status":null,"text":null}"#)
            .registrationFailure
        #expect(failure?.reason == .unknown("teapot"))
        #expect(failure?.status == nil)
    }
}
