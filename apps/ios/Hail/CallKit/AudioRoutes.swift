import AVFoundation
import HailModel
import Observation
import UIKit
import os

@MainActor
@Observable
final class AudioRoutes: AudioRouteControlling {
    private(set) var snapshot: AudioRouteSnapshot
    private(set) var speakerRequested = false

    @ObservationIgnored private let session: AVAudioSession
    @ObservationIgnored private let hasReceiver: Bool
    @ObservationIgnored private let receiverName: String
    @ObservationIgnored private var speakerName = AVAudioSession.Port.builtInSpeaker.rawValue
    @ObservationIgnored private var observations: [Task<Void, Never>] = []

    private static let logger = Logger(subsystem: CoreLog.subsystem, category: "audio")

    init(session: AVAudioSession = .sharedInstance()) {
        self.session = session
        hasReceiver = UIDevice.current.model.hasPrefix("iPhone")
        receiverName = UIDevice.current.localizedModel
        snapshot = AudioRouteSnapshot(routes: [], currentId: nil)
        refresh()
        observations = [observeRouteChanges(), observeInterruptions()]
    }

    deinit {
        for observation in observations {
            observation.cancel()
        }
    }

    func setSpeaker(_ on: Bool) async throws(CoreFailure) {
        try requestSpeaker(on)
        refresh()
    }

    func select(routeId: String) async throws(CoreFailure) {
        guard let target = AudioRouteTarget(id: routeId) else {
            throw CoreFailure.code(.invalidArgument)
        }
        refresh()
        guard snapshot.routes.contains(where: { $0.id == routeId }) else {
            throw CoreFailure.code(.notFound)
        }
        if target != .speaker {
            speakerRequested = false
        }
        switch target {
        case .speaker:
            try requestSpeaker(true)
        case .receiver:
            try selectReceiver()
        case .input(let uid):
            guard let port = session.availableInputs?.first(where: { $0.uid == uid }) else {
                throw CoreFailure.code(.notFound)
            }
            try selectInput(port)
        case .output:
            guard snapshot.currentId == routeId else {
                throw CoreFailure.code(.unavailable)
            }
        }
        refresh()
    }

    func audioSessionDidActivate() {
        apply(
            SpeakerRequestRule.afterActivation(
                requested: speakerRequested, configured: configuredForCalls, onSpeaker: onSpeaker))
        refresh()
    }

    func allCallsEnded() {
        speakerRequested = false
        if configuredForCalls && onSpeaker {
            do {
                try override(.none)
            } catch {
                Self.logger.error(
                    "the speaker was not released after the calls: \(error.logCode, privacy: .public)"
                )
            }
        }
        refresh()
    }

    private var configuredForCalls: Bool {
        session.category == .playAndRecord
    }

    private var onSpeaker: Bool {
        session.currentRoute.outputs.contains(where: { $0.portType == .builtInSpeaker })
    }

    private func requestSpeaker(_ on: Bool) throws(CoreFailure) {
        speakerRequested = false
        guard configuredForCalls else {
            speakerRequested = on
            return
        }
        try override(on ? .speaker : .none)
        speakerRequested = on
    }

    private func selectReceiver() throws(CoreFailure) {
        let inputs = session.availableInputs ?? []
        guard
            inputs.contains(where: {
                AudioRouteMapping.isExternal(AudioRouteMapping.kind(of: $0.portType))
            })
        else {
            let current = snapshot.routes.first(where: { $0.id == snapshot.currentId })
            if let current, AudioRouteMapping.isExternal(current.kind) {
                throw CoreFailure.code(.unavailable)
            }
            try requestSpeaker(false)
            return
        }
        guard let microphone = inputs.first(where: { $0.portType == .builtInMic }) else {
            throw CoreFailure.code(.unavailable)
        }
        try selectInput(microphone)
    }

    private func selectInput(_ port: AVAudioSessionPortDescription) throws(CoreFailure) {
        guard configuredForCalls else {
            throw CoreFailure.code(.unavailable)
        }
        try override(.none)
        do {
            try session.setPreferredInput(port)
        } catch {
            Self.logger.error(
                "the preferred audio input was refused: \(Self.describe(error), privacy: .public)")
            throw CoreFailure.code(.failed)
        }
    }

    private func override(_ port: AVAudioSession.PortOverride) throws(CoreFailure) {
        do {
            try session.overrideOutputAudioPort(port)
        } catch {
            Self.logger.error(
                "the audio output override was refused: \(Self.describe(error), privacy: .public)")
            throw CoreFailure.code(.failed)
        }
    }

    private func apply(_ action: SpeakerRequestAction) {
        switch action {
        case .keep:
            return
        case .drop:
            speakerRequested = false
        case .apply:
            do {
                try override(.speaker)
            } catch {
                speakerRequested = false
                Self.logger.error(
                    "the requested speaker was not applied: \(error.logCode, privacy: .public)")
            }
        }
    }

    private func routeChanged(_ reason: AVAudioSession.RouteChangeReason?) {
        apply(
            SpeakerRequestRule.afterRouteChange(
                reason, requested: speakerRequested, configured: configuredForCalls,
                onSpeaker: onSpeaker))
        refresh()
    }

    private func refresh() {
        let outputs = session.currentRoute.outputs.map(AudioPortInfo.init(port:))
        let inputs = (session.availableInputs ?? []).map(AudioPortInfo.init(port:))
        if let speaker = outputs.first(where: { $0.type == .builtInSpeaker }) {
            speakerName = speaker.name
        }
        let next = AudioRouteMapping.snapshot(
            outputs: outputs, inputs: inputs, hasReceiver: hasReceiver,
            receiverName: receiverName, speakerName: speakerName)
        if next != snapshot {
            snapshot = next
        }
    }

    private func observeRouteChanges() -> Task<Void, Never> {
        let reasons = NotificationCenter.default.notifications(
            named: AVAudioSession.routeChangeNotification, object: session
        ).map { notification in
            (notification.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt).flatMap(
                AVAudioSession.RouteChangeReason.init(rawValue:))
        }
        return Task { [weak self] in
            self?.refresh()
            for await reason in reasons {
                guard let self else {
                    return
                }
                self.routeChanged(reason)
            }
        }
    }

    private func observeInterruptions() -> Task<Void, Never> {
        let interruptions = NotificationCenter.default.notifications(
            named: AVAudioSession.interruptionNotification, object: session
        ).map { _ in () }
        return Task { [weak self] in
            self?.refresh()
            for await _ in interruptions {
                guard let self else {
                    return
                }
                self.refresh()
            }
        }
    }

    private static func describe(_ error: any Error) -> String {
        let error = error as NSError
        return "\(error.domain) \(error.code)"
    }
}
