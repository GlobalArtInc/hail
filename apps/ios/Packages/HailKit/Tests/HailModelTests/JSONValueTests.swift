import Testing

@testable import HailModel

struct JSONValueTests {
    @Test
    func integersBeyondDoublePrecisionSurviveATypedDecode() throws {
        let unsigned = try JSONValue(parsing: "18446744073709551615")
        #expect(try unsigned.decoded(as: UInt64.self) == .max)
        let signed = try JSONValue(parsing: "-9007199254740993")
        #expect(try signed.decoded(as: Int64.self) == -9_007_199_254_740_993)
        #expect(try JSONValue(parsing: "0.5") == .number(0.5))
    }
}
