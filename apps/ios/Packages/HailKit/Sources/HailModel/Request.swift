import Foundation

public struct SecretText: Hashable, Sendable, Encodable, CustomStringConvertible,
    CustomDebugStringConvertible, CustomReflectable
{
    private let text: String

    public init(_ text: String) {
        self.text = text
    }

    public var description: String { "[redacted]" }
    public var debugDescription: String { "[redacted]" }
    public var customMirror: Mirror { Mirror(self, children: []) }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(text)
    }
}

public struct ManualInput: Hashable, Sendable {
    public var label: String?
    public var displayName: String?
    public var username: String
    public var authUser: String?
    public var domain: String
    public var port: UInt16?
    public var transport: WireTransport
    public var srtp: WireSrtp
    public var password: SecretText?

    public init(
        label: String? = nil,
        displayName: String? = nil,
        username: String,
        authUser: String? = nil,
        domain: String,
        port: UInt16? = nil,
        transport: WireTransport,
        srtp: WireSrtp,
        password: SecretText? = nil
    ) {
        self.label = label
        self.displayName = displayName
        self.username = username
        self.authUser = authUser
        self.domain = domain
        self.port = port
        self.transport = transport
        self.srtp = srtp
        self.password = password
    }
}

extension ManualInput: Encodable {
    private enum CodingKeys: String, CodingKey {
        case label
        case displayName
        case username
        case authUser
        case domain
        case port
        case transport
        case srtp
        case password
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(label, forKey: .label)
        try container.encode(displayName, forKey: .displayName)
        try container.encode(username, forKey: .username)
        try container.encode(authUser, forKey: .authUser)
        try container.encode(domain, forKey: .domain)
        try container.encode(port, forKey: .port)
        try container.encode(transport, forKey: .transport)
        try container.encode(srtp, forKey: .srtp)
        try container.encodeIfPresent(password, forKey: .password)
    }
}

public enum Request: Equatable, Sendable {
    case coreStatus
    case signinDiscover(address: String)
    case signinChooseMethod(methodId: String)
    case signinAnswer(stepId: String, values: [String: SecretText])
    case signinBack
    case signinCancel
    case signinRestart
    case signinSkip
    case sessionSignOut
    case sessionAckRevoked
    case accountsRetry
    case manualCreate(ManualInput)
    case manualUpdate(id: String, input: ManualInput)
    case manualDelete(id: String)
    case callDial(accountId: String, target: String)
    case callAnswer(callId: String)
    case callDecline(callId: String, busy: Bool = false)
    case callHangup(callId: String)
    case callHold(callId: String)
    case callResume(callId: String)
    case callSetMute(callId: String, muted: Bool)
    case callDtmf(callId: String, digits: String)
    case callTransferBlind(callId: String, target: String)
    case callConsultStart(callId: String, accountId: String, target: String)
    case callTransferComplete(callId: String)
    case callConsultCancel(callId: String)
    case callTransferRequestAccept(transferId: String)
    case callTransferRequestReject(transferId: String)
    case callSetDnd(enabled: Bool)
    case audioSelect(role: WireAudioRole, device: String)
    case audioSession(active: Bool)
    case appLifecycle(phase: WireLifecyclePhase)
    case historyPage(cursor: String? = nil, search: String? = nil)
    case historyDelete(id: String)
    case historyClear
    case historyMarkSeen
    case directorySearch(text: String, cursor: String? = nil, limit: Int? = nil)

    public var command: String {
        switch self {
        case .coreStatus: "core_status"
        case .signinDiscover: "signin_discover"
        case .signinChooseMethod: "signin_choose_method"
        case .signinAnswer: "signin_answer"
        case .signinBack: "signin_back"
        case .signinCancel: "signin_cancel"
        case .signinRestart: "signin_restart"
        case .signinSkip: "signin_skip"
        case .sessionSignOut: "session_sign_out"
        case .sessionAckRevoked: "session_ack_revoked"
        case .accountsRetry: "accounts_retry"
        case .manualCreate: "manual_create"
        case .manualUpdate: "manual_update"
        case .manualDelete: "manual_delete"
        case .callDial: "call_dial"
        case .callAnswer: "call_answer"
        case .callDecline: "call_decline"
        case .callHangup: "call_hangup"
        case .callHold: "call_hold"
        case .callResume: "call_resume"
        case .callSetMute: "call_set_mute"
        case .callDtmf: "call_dtmf"
        case .callTransferBlind: "call_transfer_blind"
        case .callConsultStart: "call_consult_start"
        case .callTransferComplete: "call_transfer_complete"
        case .callConsultCancel: "call_consult_cancel"
        case .callTransferRequestAccept: "call_transfer_request_accept"
        case .callTransferRequestReject: "call_transfer_request_reject"
        case .callSetDnd: "call_set_dnd"
        case .audioSelect: "audio_select"
        case .audioSession: "audio_session"
        case .appLifecycle: "app_lifecycle"
        case .historyPage: "history_page"
        case .historyDelete: "history_delete"
        case .historyClear: "history_clear"
        case .historyMarkSeen: "history_mark_seen"
        case .directorySearch: "directory_search"
        }
    }

    func arguments() throws -> [String: JSONValue]? {
        switch self {
        case .coreStatus, .signinBack, .signinCancel, .signinRestart, .signinSkip,
            .sessionSignOut, .sessionAckRevoked, .accountsRetry, .historyClear, .historyMarkSeen:
            return nil
        case .signinDiscover(let address):
            return ["address": .string(address)]
        case .signinChooseMethod(let methodId):
            return ["methodId": .string(methodId)]
        case .signinAnswer(let stepId, let values):
            return [
                "stepId": .string(stepId),
                "values": try JSONValue(encoding: values),
            ]
        case .manualCreate(let input):
            return try JSONValue(encoding: input).objectValue
        case .manualUpdate(let id, let input):
            return ["id": .string(id), "input": try JSONValue(encoding: input)]
        case .manualDelete(let id), .historyDelete(let id):
            return ["id": .string(id)]
        case .callDial(let accountId, let target):
            return ["accountId": .string(accountId), "target": .string(target)]
        case .callAnswer(let callId), .callHangup(let callId),
            .callHold(let callId), .callResume(let callId), .callTransferComplete(let callId),
            .callConsultCancel(let callId):
            return ["callId": .string(callId)]
        case .callDecline(let callId, let busy):
            var members: [String: JSONValue] = ["callId": .string(callId)]
            if busy {
                members["busy"] = .bool(true)
            }
            return members
        case .callSetMute(let callId, let muted):
            return ["callId": .string(callId), "muted": .bool(muted)]
        case .callDtmf(let callId, let digits):
            return ["callId": .string(callId), "digits": .string(digits)]
        case .callTransferBlind(let callId, let target):
            return ["callId": .string(callId), "target": .string(target)]
        case .callConsultStart(let callId, let accountId, let target):
            return [
                "callId": .string(callId), "accountId": .string(accountId),
                "target": .string(target),
            ]
        case .callTransferRequestAccept(let transferId),
            .callTransferRequestReject(let transferId):
            return ["transferId": .string(transferId)]
        case .callSetDnd(let enabled):
            return ["enabled": .bool(enabled)]
        case .audioSelect(let role, let device):
            return ["role": .string(role.wireValue), "device": .string(device)]
        case .audioSession(let active):
            return ["active": .bool(active)]
        case .appLifecycle(let phase):
            return ["phase": .string(phase.wireValue)]
        case .historyPage(let cursor, let search):
            var members: [String: JSONValue] = [:]
            members["cursor"] = cursor.map(JSONValue.string)
            members["search"] = search.map(JSONValue.string)
            return members
        case .directorySearch(let text, let cursor, let limit):
            var members: [String: JSONValue] = ["text": .string(text)]
            members["cursor"] = cursor.map(JSONValue.string)
            members["limit"] = limit.map(JSONValue.int)
            return members
        }
    }

    public func jsonString() throws -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        return String(decoding: try encoder.encode(self), as: UTF8.self)
    }
}

extension Request: Encodable {
    private enum CodingKeys: String, CodingKey {
        case cmd
        case args
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(command, forKey: .cmd)
        if let arguments = try arguments() {
            try container.encode(arguments, forKey: .args)
        }
    }
}

extension Request: CustomStringConvertible, CustomDebugStringConvertible {
    public var description: String { command }
    public var debugDescription: String { command }
}
