import Foundation

public struct CallTimeline: Equatable, Sendable {
    public var reported: TimeInterval?
    public var registered: TimeInterval?
    public var ringing: TimeInterval?
    public var audioActivated: TimeInterval?
    public var established: TimeInterval?

    public init() {}

    public var reportToRegisteredAndRinging: TimeInterval? {
        guard let reported, let registered, let ringing else {
            return nil
        }
        return max(registered, ringing) - reported
    }
}
