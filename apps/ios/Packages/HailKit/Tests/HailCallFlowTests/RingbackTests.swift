import HailCallFlow
import HailModel
import Testing

struct RingbackTests {
    @Test func ringbackPlaysOnlyForARingingCallWithoutEarlyMediaOnAnActiveSession() {
        let ringing = wireCall("c2", .outgoing, .ringing, consultFor: "c1")
        let held = wireCall("c1", .outgoing, .established, media: .held)
        #expect(Ringback.wanted(calls: [held, ringing], audioActive: true))
        #expect(!Ringback.wanted(calls: [held, ringing], audioActive: false))
        #expect(
            !Ringback.wanted(
                calls: [ringing, wireCall("c3", .outgoing, .earlyMedia)], audioActive: true))
        #expect(
            !Ringback.wanted(
                calls: [ringing, wireCall("c1", .incoming, .established)], audioActive: true))
        #expect(!Ringback.wanted(calls: [wireCall("c1", .incoming, .incoming)], audioActive: true))
    }
}
