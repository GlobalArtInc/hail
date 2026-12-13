import HailModel
import Testing

struct LifecycleGateTests {
    @Test func backgroundWithoutADialIsSentAtOnce() {
        var gate = LifecycleGate()
        #expect(gate.sceneChanged(to: .background, settingUpCall: false) == .background)
        #expect(!gate.holding)
    }

    @Test func backgroundDuringADialWaitsUntilTheDialSettles() {
        var gate = LifecycleGate()
        #expect(gate.setupChanged(true) == nil)
        #expect(gate.sceneChanged(to: .background, settingUpCall: true) == nil)
        #expect(gate.holding)
        #expect(gate.coreStarted() == nil)
        #expect(gate.setupChanged(false) == .background)
        #expect(!gate.holding)
    }

    @Test func foregroundDuringAHoldIsSentAndDropsTheHold() {
        var gate = LifecycleGate()
        #expect(gate.sceneChanged(to: .background, settingUpCall: true) == nil)
        #expect(gate.sceneChanged(to: .foreground, settingUpCall: true) == .foreground)
        #expect(!gate.holding)
        #expect(gate.setupChanged(false) == nil)
    }

    @Test func repeatedBackgroundDuringAHoldIsSentOnce() {
        var gate = LifecycleGate()
        #expect(gate.sceneChanged(to: .background, settingUpCall: true) == nil)
        #expect(gate.sceneChanged(to: .background, settingUpCall: true) == nil)
        #expect(gate.setupChanged(false) == .background)
        #expect(gate.setupChanged(false) == nil)
    }

    @Test func aRunningCoreGetsTheLatestPhaseUnlessItIsHeld() {
        var gate = LifecycleGate()
        #expect(gate.coreStarted() == nil)
        #expect(gate.sceneChanged(to: .background, settingUpCall: false) == .background)
        #expect(gate.sceneChanged(to: .foreground, settingUpCall: false) == .foreground)
        #expect(gate.coreStarted() == .foreground)
        #expect(gate.sceneChanged(to: .background, settingUpCall: true) == nil)
        #expect(gate.coreStarted() == nil)
        #expect(gate.holding)
    }

    @Test func theTailOfASentPhaseFollowsTheHold() {
        var gate = LifecycleGate()
        #expect(gate.sceneChanged(to: .foreground, settingUpCall: false) == .foreground)
        #expect(gate.sceneChanged(to: .background, settingUpCall: true) == nil)
        #expect(gate.sent(.foreground) == nil)
        #expect(gate.holding)
        #expect(gate.setupChanged(false) == .background)
        #expect(gate.sent(.background) == nil)
    }
}
