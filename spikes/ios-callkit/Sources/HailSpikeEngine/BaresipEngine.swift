import CallFlow
import Foundation
import HailSpikeEngineC

public struct SpikeAccount: Sendable {
    public var aor: String
    public var authPassword: String?
    public var caPEM: String?

    public init(aor: String, authPassword: String?, caPEM: String?) {
        self.aor = aor
        self.authPassword = authPassword
        self.caPEM = caPEM
    }
}

public struct EngineCommandError: Error, Equatable, CustomStringConvertible {
    public let command: String
    public let code: Int32

    public var description: String {
        "\(command) failed with error \(code)"
    }
}

final class EventSink: Sendable {
    let deliver: @Sendable (EngineEvent) -> Void

    init(deliver: @escaping @Sendable (EngineEvent) -> Void) {
        self.deliver = deliver
    }
}

private func engineEvent(
    _ event: Int32, _ code: Int32, _ text: UnsafePointer<CChar>?, _ arg: UnsafeMutableRawPointer?
) {
    guard let arg else {
        return
    }
    let sink = Unmanaged<EventSink>.fromOpaque(arg).takeUnretainedValue()
    let detail = text.map { String(cString: $0) } ?? ""
    switch UInt32(bitPattern: event) {
    case HAIL_SPIKE_REGISTERED.rawValue:
        sink.deliver(.registered)
    case HAIL_SPIKE_REGISTER_FAILED.rawValue:
        sink.deliver(.registrationFailed(reason: detail))
    case HAIL_SPIKE_INCOMING.rawValue:
        sink.deliver(.incoming(peer: detail))
    case HAIL_SPIKE_RINGING.rawValue:
        sink.deliver(.ringing)
    case HAIL_SPIKE_ESTABLISHED.rawValue:
        sink.deliver(.established)
    case HAIL_SPIKE_CLOSED.rawValue:
        sink.deliver(.closed(reason: detail))
    case HAIL_SPIKE_COMMAND_FAILED.rawValue:
        sink.deliver(.commandFailed(command: detail, code: code))
    default:
        sink.deliver(.commandFailed(command: "unknown event \(event)", code: code))
    }
}

private func withOptionalCString<Result>(
    _ text: String?, _ body: (UnsafePointer<CChar>?) -> Result
) -> Result {
    guard let text else {
        return body(nil)
    }
    return text.withCString { body($0) }
}

@MainActor
public final class BaresipEngine: CallEngine {
    private let account: SpikeAccount
    private var sink: Unmanaged<EventSink>?

    public var onEvent: ((EngineEvent) -> Void)?

    public init(account: SpikeAccount) {
        self.account = account
    }

    public func register() throws {
        guard sink == nil else {
            return
        }
        let retained = Unmanaged.passRetained(
            EventSink { [weak self] event in
                DispatchQueue.main.async {
                    MainActor.assumeIsolated {
                        self?.onEvent?(event)
                    }
                }
            })
        let code = account.aor.withCString { aor in
            withOptionalCString(account.authPassword) { password in
                withOptionalCString(account.caPEM) { ca in
                    var config = hail_spike_config(aor: aor, auth_pass: password, ca_pem: ca)
                    return hail_spike_start(&config, engineEvent, retained.toOpaque())
                }
            }
        }
        guard code == 0 else {
            retained.release()
            throw EngineCommandError(command: "start", code: code)
        }
        sink = retained
    }

    public func dial(_ uri: String) throws {
        try check("dial", uri.withCString { hail_spike_dial($0) })
    }

    public func answer() throws {
        try check("answer", hail_spike_answer())
    }

    public func hangup() throws {
        try check("hangup", hail_spike_hangup())
    }

    public func setHold(_ held: Bool) throws {
        try check(held ? "hold" : "resume", hail_spike_hold(held))
    }

    public func stop() throws {
        guard let retained = sink else {
            return
        }
        try check("stop", hail_spike_stop())
        sink = nil
        retained.release()
    }

    private func check(_ command: String, _ code: Int32) throws {
        guard code == 0 else {
            throw EngineCommandError(command: command, code: code)
        }
    }
}
