import AVFoundation
import Testing

private let microphone = AudioPortInfo(
    uid: "Built-In Microphone", type: .builtInMic, name: "iPhone Microphone")

private func port(_ uid: String, _ type: AVAudioSession.Port, _ name: String) -> AudioPortInfo {
    AudioPortInfo(uid: uid, type: type, name: name)
}

private func map(outputs: [AudioPortInfo], inputs: [AudioPortInfo], hasReceiver: Bool = true)
    -> AudioRouteSnapshot
{
    AudioRouteMapping.snapshot(
        outputs: outputs, inputs: inputs, hasReceiver: hasReceiver, receiverName: "iPhone",
        speakerName: "Speaker")
}

private let builtIns = [
    AudioRoute(id: "receiver", kind: .receiver, name: "iPhone"),
    AudioRoute(id: "speaker", kind: .speaker, name: "Speaker"),
]

struct AudioRouteMappingTests {
    @Test(arguments: [
        (AVAudioSession.Port.builtInReceiver, AudioRouteKind.receiver),
        (.builtInMic, .receiver),
        (.builtInSpeaker, .speaker),
        (.bluetoothHFP, .bluetooth),
        (.bluetoothLE, .bluetooth),
        (.bluetoothA2DP, .bluetooth),
        (.headphones, .wired),
        (.headsetMic, .wired),
        (.carAudio, .other),
        (.usbAudio, .other),
    ])
    func portKind(type: AVAudioSession.Port, kind: AudioRouteKind) {
        #expect(AudioRouteMapping.kind(of: type) == kind)
    }

    @Test func receiverIsCurrentOnTheBuiltInRoute() {
        let snapshot = map(
            outputs: [port("Built-In Receiver", .builtInReceiver, "Receiver")],
            inputs: [microphone])
        #expect(snapshot == AudioRouteSnapshot(routes: builtIns, currentId: "receiver"))
    }

    @Test func speakerIsCurrentWhenTheOutputIsTheSpeaker() {
        let snapshot = map(
            outputs: [port("Speaker", .builtInSpeaker, "Speaker")], inputs: [microphone])
        #expect(snapshot == AudioRouteSnapshot(routes: builtIns, currentId: "speaker"))
    }

    @Test func bluetoothHandsFreeIsOneRouteForItsInputAndOutput() {
        let headset = port("AA:BB-tsco", .bluetoothHFP, "AirPods")
        let snapshot = map(outputs: [headset], inputs: [microphone, headset])
        let route = AudioRoute(id: "input:AA:BB-tsco", kind: .bluetooth, name: "AirPods")
        #expect(snapshot == AudioRouteSnapshot(routes: builtIns + [route], currentId: route.id))
    }

    @Test(arguments: [
        AudioPortInfo(uid: "Wired Headphones", type: .headphones, name: "Headphones"),
        AudioPortInfo(uid: "Speaker", type: .builtInSpeaker, name: "Speaker"),
    ])
    func wiredHeadsetKeepsItsOwnNameOnEveryOutput(output: AudioPortInfo) {
        let snapshot = map(
            outputs: [output],
            inputs: [microphone, port("Wired Microphone", .headsetMic, "Headset Microphone")])
        #expect(snapshot.routes.last?.name == "Headset Microphone")
    }

    @Test func outputWithoutAnInputIsItsOwnRoute() {
        let snapshot = map(outputs: [port("car-1", .carAudio, "Car")], inputs: [microphone])
        let route = AudioRoute(id: "output:car-1", kind: .other, name: "Car")
        #expect(snapshot == AudioRouteSnapshot(routes: builtIns + [route], currentId: route.id))
    }

    @Test func externalRoutesFollowTheBuiltInsInSystemOrderOnce() {
        let wired = port("Wired Microphone", .headsetMic, "Headset Microphone")
        let first = port("A-tsco", .bluetoothHFP, "Car Kit")
        let second = port("B-tsco", .bluetoothLE, "Hearing Aid")
        let snapshot = map(
            outputs: [port("Speaker", .builtInSpeaker, "Speaker")],
            inputs: [second, microphone, wired, first, second])
        #expect(
            snapshot.routes.map(\.id) == [
                "receiver", "speaker", "input:B-tsco", "input:Wired Microphone", "input:A-tsco",
            ])
        #expect(snapshot.currentId == "speaker")
    }

    @Test func noReceiverAndNoOutputMeansNoCurrentRoute() {
        let snapshot = map(outputs: [], inputs: [], hasReceiver: false)
        #expect(snapshot == AudioRouteSnapshot(routes: [builtIns[1]], currentId: nil))
    }

    @Test(arguments: ["", "earpiece", "input:", "output:"])
    func malformedRouteIdsAreRejected(id: String) {
        #expect(AudioRouteTarget(id: id) == nil)
    }

    @Test func routeIdsRoundTrip() {
        let targets: [AudioRouteTarget] = [.receiver, .speaker, .input("A:B"), .output("C")]
        #expect(targets.map { AudioRouteTarget(id: $0.id) } == targets)
    }

    @Test func noRequestMeansNoAction() {
        #expect(
            SpeakerRequestRule.afterRouteChange(
                .categoryChange, requested: false, configured: true, onSpeaker: false) == .keep)
    }

    @Test func aNewDeviceDropsTheRequest() {
        #expect(
            SpeakerRequestRule.afterRouteChange(
                .newDeviceAvailable, requested: true, configured: true, onSpeaker: true) == .drop)
    }

    @Test(arguments: [AVAudioSession.RouteChangeReason.categoryChange, .wakeFromSleep])
    func aLostOverrideIsAppliedAgain(reason: AVAudioSession.RouteChangeReason) {
        #expect(
            SpeakerRequestRule.afterRouteChange(
                reason, requested: true, configured: true, onSpeaker: false) == .apply)
    }

    @Test(arguments: [
        AVAudioSession.RouteChangeReason.override, .oldDeviceUnavailable, .routeConfigurationChange,
    ])
    func otherRouteChangesKeepTheRequestWithoutApplyingIt(
        reason: AVAudioSession.RouteChangeReason
    ) {
        #expect(
            SpeakerRequestRule.afterRouteChange(
                reason, requested: true, configured: true, onSpeaker: false) == .keep)
    }

    @Test func aRequestWaitsForTheCallCategory() {
        #expect(
            SpeakerRequestRule.afterRouteChange(
                .categoryChange, requested: true, configured: false, onSpeaker: false) == .keep)
    }

    @Test(arguments: [(false, SpeakerRequestAction.apply), (true, .keep)])
    func activationAppliesTheRequestUnlessOnSpeaker(
        onSpeaker: Bool, expected: SpeakerRequestAction
    ) {
        #expect(
            SpeakerRequestRule.afterActivation(
                requested: true, configured: true, onSpeaker: onSpeaker) == expected)
    }
}
