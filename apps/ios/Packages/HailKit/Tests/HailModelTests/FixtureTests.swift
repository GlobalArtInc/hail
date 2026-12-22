import Foundation
import Testing

@testable import HailModel

struct FixtureTests {
    @Test(arguments: try Fixtures.names())
    func everyFixtureDecodesAndKeepsEveryField(name: String) throws {
        let source = try Fixtures.json(name)
        let encoded: JSONValue
        if name.hasPrefix("snapshot-") || name.hasPrefix("slice-") {
            encoded = try JSONValue(encoding: Fixtures.message(name))
        } else if name == "directory-results.json" {
            let results = try JSONDecoder().decode(
                [WireDirectoryResult].self, from: Fixtures.data(name))
            let ann = WireDirectoryEntry(
                id: "u1",
                name: "Ann Lee",
                extensions: ["201"],
                email: "ann@example.org",
                department: nil,
                avatar: "h0123456789abcdef",
                source: "https://hail.example.org")
            let bo = WireDirectoryEntry(
                id: "u2",
                name: "Bo Chen",
                extensions: [],
                email: nil,
                department: "Support",
                avatar: nil,
                source: "https://hail.example.org")
            #expect(
                results == [
                    .page(WireDirectoryPage(entries: [ann, bo], nextCursor: "opaque-2")),
                    .rateLimited(retryAfterSecs: 7),
                    .unavailable(retryAfterSecs: nil),
                    .superseded,
                ])
            return
        } else if name == "history-page.json" {
            encoded = try JSONValue(
                encoding: JSONDecoder().decode(WireHistoryPage.self, from: Fixtures.data(name)))
        } else if name == "error-codes.json" {
            let codes = try JSONDecoder().decode([ErrorCode].self, from: Fixtures.data(name))
            for code in codes {
                if case .unknown(let value) = code {
                    Issue.record("error code \(value) is not mirrored")
                }
            }
            encoded = try JSONValue(encoding: codes)
        } else {
            throw FixtureError.unclassified(name)
        }
        #expect(encoded.strippingNulls() == source.strippingNulls())
    }

    @Test
    func theSignedInSnapshotReadsFieldByField() throws {
        let state = try Fixtures.state("snapshot-signed-in.json")
        #expect(state.session.kind == .signedIn)
        #expect(state.session.server?.devMode == true)
        #expect(state.secretStore.backend == .loginKeychain)
        #expect(
            state.accounts.map(\.status)
                == [.registered, .waitingNetwork, .offByPolicy, .failed])
        #expect(
            state.accounts.last?.registrationFailure
                == WireRegistrationFailure(reason: .forbidden, status: 403, text: "403 Forbidden"))
        #expect(state.manualPolicy == .allowDomains)
        #expect(state.lastCallFailure?.status == 404)
        #expect(state.history == WireHistory(rev: 3, seenUntilMs: 1_765_000_000_000))
    }

    @Test
    func aSignInSliceCarriesRetryAfterOnlyWhileWaiting() throws {
        guard
            case .slice(_, .signIn(let waiting)) = try Fixtures.message("slice-sign-in-locked.json"),
            case .slice(_, .signIn(let timedOut)) = try Fixtures.message(
                "slice-sign-in-timed-out.json")
        else {
            Issue.record("expected signIn slices")
            return
        }
        #expect(waiting.retryAfterSecs == 42)
        #expect(timedOut.retryAfterSecs == nil)
        #expect(timedOut.failure == .timedOut)
    }

    @Test
    func anUnknownEnumValueDecodesToUnknownAndEncodesBack() throws {
        let source = #"{"kind":"teleported","revoked":false,"server":null,"reachable":true}"#
        let session = try JSONDecoder().decode(WireSession.self, from: Data(source.utf8))
        #expect(session.kind == .unknown("teleported"))
        #expect(try JSONValue(encoding: session) == JSONValue(parsing: source).strippingNulls())
    }

    @Test
    func everyKnownValueRoundTripsThroughItsName() {
        func check<Value: WireEnum>(_: Value.Type) {
            for (name, value) in Value.known {
                #expect(Value(wireValue: name) == value)
                #expect(value.wireValue == name)
            }
        }
        check(ErrorCode.self)
        check(CoreStatus.self)
        check(SecretBackend.self)
        check(WireSessionKind.self)
        check(WireAccountKind.self)
        check(WireAccountStatus.self)
        check(WireTransport.self)
        check(WireSrtp.self)
        check(WireManualPolicy.self)
        check(WireMediaPath.self)
        check(WireSignalling.self)
        check(WireMediaEncryption.self)
        check(WireSignInStep.self)
        check(WireMethodKind.self)
        check(WireFieldKind.self)
        check(WireSignInFailure.self)
        check(WireCallDirection.self)
        check(WireCallPhase.self)
        check(WireCallMedia.self)
        check(WireTransferKind.self)
        check(WireTransferStage.self)
        check(WireCallFailureReason.self)
        check(WireHistoryKind.self)
        check(WireAudioRole.self)
        check(NoticeKind.self)
    }

    @Test
    func aNoticeKeepsItsKindAndDetails() throws {
        let source =
            #"{"type":"notice","rev":9,"notice":{"kind":"call_ended","callId":"4","status":486}}"#
        let message = try Message(json: source)
        guard case .notice(let rev, let notice) = message else {
            Issue.record("expected a notice")
            return
        }
        #expect(rev == 9)
        #expect(notice.kind == .callEnded)
        #expect(notice.details["callId"] == .string("4"))
        #expect(try JSONValue(encoding: message) == JSONValue(parsing: source))
    }
}
