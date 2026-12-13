import Foundation
import Testing

@testable import HailModel

struct RequestTests {
    struct Case: Sendable, CustomTestStringConvertible {
        let request: Request
        let json: String
        var testDescription: String { request.command }
    }

    static let manual = ManualInput(
        label: "Home", username: "alice", domain: "home.example", port: 5061,
        transport: .tls, srtp: .required, password: SecretText("hunter2"))

    static let cases: [Case] = [
        Case(request: .coreStatus, json: #"{"cmd":"core_status"}"#),
        Case(
            request: .signinDiscover(address: "alice@example.org"),
            json: #"{"cmd":"signin_discover","args":{"address":"alice@example.org"}}"#),
        Case(
            request: .signinChooseMethod(methodId: "sso"),
            json: #"{"cmd":"signin_choose_method","args":{"methodId":"sso"}}"#),
        Case(
            request: .signinAnswer(stepId: "step-2", values: ["password": SecretText("pw")]),
            json: #"{"cmd":"signin_answer","args":{"stepId":"step-2","values":{"password":"pw"}}}"#),
        Case(request: .signinBack, json: #"{"cmd":"signin_back"}"#),
        Case(request: .signinCancel, json: #"{"cmd":"signin_cancel"}"#),
        Case(request: .signinRestart, json: #"{"cmd":"signin_restart"}"#),
        Case(request: .signinSkip, json: #"{"cmd":"signin_skip"}"#),
        Case(request: .sessionSignOut, json: #"{"cmd":"session_sign_out"}"#),
        Case(request: .sessionAckRevoked, json: #"{"cmd":"session_ack_revoked"}"#),
        Case(request: .accountsRetry, json: #"{"cmd":"accounts_retry"}"#),
        Case(
            request: .manualCreate(manual),
            json: """
                {"cmd":"manual_create","args":{"label":"Home","displayName":null,"username":"alice",\
                "authUser":null,"domain":"home.example","port":5061,"transport":"tls",\
                "srtp":"required","password":"hunter2"}}
                """),
        Case(
            request: .manualUpdate(
                id: "m1",
                input: ManualInput(
                    username: "alice", domain: "home.example", transport: .auto, srtp: .off)),
            json: """
                {"cmd":"manual_update","args":{"id":"m1","input":{"label":null,"displayName":null,\
                "username":"alice","authUser":null,"domain":"home.example","port":null,\
                "transport":"auto","srtp":"off"}}}
                """),
        Case(
            request: .manualDelete(id: "m1"),
            json: #"{"cmd":"manual_delete","args":{"id":"m1"}}"#),
        Case(
            request: .callDial(accountId: "line-1", target: "201"),
            json: #"{"cmd":"call_dial","args":{"accountId":"line-1","target":"201"}}"#),
        Case(
            request: .callAnswer(callId: "4"), json: #"{"cmd":"call_answer","args":{"callId":"4"}}"#
        ),
        Case(
            request: .callDecline(callId: "4"),
            json: #"{"cmd":"call_decline","args":{"callId":"4"}}"#),
        Case(
            request: .callDecline(callId: "4", busy: true),
            json: #"{"cmd":"call_decline","args":{"busy":true,"callId":"4"}}"#),
        Case(
            request: .callHangup(callId: "4"),
            json: #"{"cmd":"call_hangup","args":{"callId":"4"}}"#),
        Case(request: .callHold(callId: "4"), json: #"{"cmd":"call_hold","args":{"callId":"4"}}"#),
        Case(
            request: .callResume(callId: "4"),
            json: #"{"cmd":"call_resume","args":{"callId":"4"}}"#),
        Case(
            request: .callSetMute(callId: "4", muted: true),
            json: #"{"cmd":"call_set_mute","args":{"callId":"4","muted":true}}"#),
        Case(
            request: .callDtmf(callId: "4", digits: "12#"),
            json: #"{"cmd":"call_dtmf","args":{"callId":"4","digits":"12#"}}"#),
        Case(
            request: .callTransferBlind(callId: "4", target: "204"),
            json: #"{"cmd":"call_transfer_blind","args":{"callId":"4","target":"204"}}"#),
        Case(
            request: .callConsultStart(callId: "4", accountId: "line-1", target: "203"),
            json: """
                {"cmd":"call_consult_start","args":{"callId":"4","accountId":"line-1","target":"203"}}
                """),
        Case(
            request: .callTransferComplete(callId: "4"),
            json: #"{"cmd":"call_transfer_complete","args":{"callId":"4"}}"#),
        Case(
            request: .callConsultCancel(callId: "4"),
            json: #"{"cmd":"call_consult_cancel","args":{"callId":"4"}}"#),
        Case(
            request: .callTransferRequestAccept(transferId: "2"),
            json: #"{"cmd":"call_transfer_request_accept","args":{"transferId":"2"}}"#),
        Case(
            request: .callTransferRequestReject(transferId: "2"),
            json: #"{"cmd":"call_transfer_request_reject","args":{"transferId":"2"}}"#),
        Case(
            request: .callSetDnd(enabled: true),
            json: #"{"cmd":"call_set_dnd","args":{"enabled":true}}"#),
        Case(
            request: .audioSelect(role: .ring, device: "default"),
            json: #"{"cmd":"audio_select","args":{"role":"ring","device":"default"}}"#),
        Case(
            request: .audioSession(active: true),
            json: #"{"cmd":"audio_session","args":{"active":true}}"#),
        Case(
            request: .appLifecycle(phase: .foreground),
            json: #"{"cmd":"app_lifecycle","args":{"phase":"foreground"}}"#),
        Case(
            request: .appLifecycle(phase: .background),
            json: #"{"cmd":"app_lifecycle","args":{"phase":"background"}}"#),
        Case(request: .historyPage(), json: #"{"cmd":"history_page","args":{}}"#),
        Case(
            request: .historyPage(cursor: "c1", search: "ann"),
            json: #"{"cmd":"history_page","args":{"cursor":"c1","search":"ann"}}"#),
        Case(
            request: .historyDelete(id: "42"),
            json: #"{"cmd":"history_delete","args":{"id":"42"}}"#),
        Case(request: .historyClear, json: #"{"cmd":"history_clear"}"#),
        Case(request: .historyMarkSeen, json: #"{"cmd":"history_mark_seen"}"#),
        Case(
            request: .directorySearch(text: "an"),
            json: #"{"cmd":"directory_search","args":{"text":"an"}}"#),
        Case(
            request: .directorySearch(text: "an", cursor: "c2", limit: 20),
            json: #"{"cmd":"directory_search","args":{"text":"an","cursor":"c2","limit":20}}"#),
    ]

    @Test(arguments: cases)
    func theEncodingMatchesTheBridgeTable(testCase: Case) throws {
        let encoded = try JSONValue(parsing: testCase.request.jsonString())
        #expect(encoded == (try JSONValue(parsing: testCase.json)))
    }

    @Test
    func aSecretNeverShowsInTextOrDumps() {
        let request = Request.signinAnswer(stepId: "s", values: ["password": SecretText("hunter2")])
        #expect(!"\(request)".contains("hunter2"))
        #expect(!String(reflecting: request).contains("hunter2"))
        #expect(!String(describing: Self.manual).contains("hunter2"))
        var dumped = ""
        dump(Self.manual.password, to: &dumped)
        #expect(!dumped.contains("hunter2"))
    }
}
