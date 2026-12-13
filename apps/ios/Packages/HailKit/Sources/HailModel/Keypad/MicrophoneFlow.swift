public enum MicrophoneAccess: Equatable, Sendable {
    case undetermined
    case granted
    case denied
}

public struct MicrophoneFlow: Equatable, Sendable {
    public enum Step: Equatable, Sendable {
        case prompt
        case denied
        case finished
    }

    public private(set) var step: Step

    public init(access: MicrophoneAccess) {
        step = access == .undetermined ? .prompt : .finished
    }

    public init(step: Step) {
        self.step = step
    }

    public mutating func answered(_ access: MicrophoneAccess) {
        guard step == .prompt else {
            return
        }
        switch access {
        case .undetermined: break
        case .granted: step = .finished
        case .denied: step = .denied
        }
    }

    public mutating func accessChanged(_ access: MicrophoneAccess) {
        if access == .granted, step != .finished {
            step = .finished
        }
    }

    public mutating func continued() {
        if step == .denied {
            step = .finished
        }
    }
}
