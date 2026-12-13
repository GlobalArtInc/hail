import HailModel

struct LifecycleGate: Equatable {
    private(set) var desired: WireLifecyclePhase?
    private(set) var settingUpCall = false
    private(set) var holding = false

    mutating func sceneChanged(to phase: WireLifecyclePhase, settingUpCall: Bool)
        -> WireLifecyclePhase?
    {
        desired = phase
        self.settingUpCall = settingUpCall
        return release(phase)
    }

    mutating func coreStarted() -> WireLifecyclePhase? {
        desired.flatMap { release($0) }
    }

    mutating func sent(_ phase: WireLifecyclePhase) -> WireLifecyclePhase? {
        guard let desired, desired != phase else {
            return nil
        }
        return release(desired)
    }

    mutating func setupChanged(_ settingUpCall: Bool) -> WireLifecyclePhase? {
        let ended = self.settingUpCall && !settingUpCall
        self.settingUpCall = settingUpCall
        guard ended, holding, let desired else {
            return nil
        }
        return release(desired)
    }

    private mutating func release(_ phase: WireLifecyclePhase) -> WireLifecyclePhase? {
        guard phase == .foreground || !settingUpCall else {
            holding = true
            return nil
        }
        holding = false
        return phase
    }
}
