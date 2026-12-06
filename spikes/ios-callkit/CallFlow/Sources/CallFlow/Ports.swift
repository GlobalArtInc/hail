import Foundation

public enum EngineEvent: Equatable, Sendable {
    case registered
    case registrationFailed(reason: String)
    case incoming(peer: String)
    case ringing
    case established
    case closed(reason: String)
    case commandFailed(command: String, code: Int32)
}

public enum CallEndReason: Equatable, Sendable {
    case failed
    case remoteEnded
}

@MainActor
public protocol CallEngine: AnyObject {
    func register() throws
    func dial(_ uri: String) throws
    func answer() throws
    func hangup() throws
    func setHold(_ held: Bool) throws
}

@MainActor
public protocol CallReporter: AnyObject {
    func reportOutgoingStartedConnecting(_ id: UUID)
    func reportOutgoingConnected(_ id: UUID)
    func reportEnded(_ id: UUID, reason: CallEndReason)
}

public protocol MonotonicClock: Sendable {
    func now() -> TimeInterval
}

public struct SystemUptimeClock: MonotonicClock {
    public init() {}

    public func now() -> TimeInterval {
        ProcessInfo.processInfo.systemUptime
    }
}
