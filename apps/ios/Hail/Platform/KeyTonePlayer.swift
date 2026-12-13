import AVFoundation
import os

@MainActor
final class KeyTonePlayer: NSObject, KeyTones, AVAudioPlayerDelegate {
    private static let logger = Logger(subsystem: CoreLog.subsystem, category: "keytones")

    private let context: @MainActor () -> KeyToneContext
    private var players: [Character: AVAudioPlayer] = [:]
    private var releasesSession = false

    init(context: @escaping @MainActor () -> KeyToneContext) {
        self.context = context
        super.init()
    }

    func play(_ key: Character) {
        guard let tone = DTMFTone(key: key) else {
            Self.logger.error("a key tone was asked for a key without a tone")
            return
        }
        let current = context()
        switch current {
        case .callPending:
            return
        case .idle:
            guard prepareSessionOutsideCall() else {
                return
            }
        case .inCall:
            break
        }
        guard let player = player(for: key, tone: tone) else {
            return
        }
        player.stop()
        player.currentTime = 0
        guard player.play() else {
            Self.logger.error("a key tone did not start")
            return
        }
        if current == .idle {
            releasesSession = true
        }
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        Task { @MainActor [weak self] in
            self?.toneEnded()
        }
    }

    nonisolated func audioPlayerDecodeErrorDidOccur(_ player: AVAudioPlayer, error: (any Error)?) {
        Task { @MainActor [weak self] in
            Self.logger.error("a key tone stopped on a decode error")
            self?.toneEnded()
        }
    }

    private func toneEnded() {
        guard releasesSession else {
            return
        }
        guard context() == .idle else {
            releasesSession = false
            return
        }
        guard !players.values.contains(where: \.isPlaying) else {
            return
        }
        releasesSession = false
        do {
            try AVAudioSession.sharedInstance().setActive(
                false, options: .notifyOthersOnDeactivation)
        } catch {
            Self.logger.error(
                "the key tone audio session was not released: \((error as NSError).code, privacy: .public)"
            )
        }
    }

    private func prepareSessionOutsideCall() -> Bool {
        let session = AVAudioSession.sharedInstance()
        if session.category == .ambient && session.mode == .default
            && session.categoryOptions.contains(.mixWithOthers)
        {
            return true
        }
        do {
            try session.setCategory(.ambient, mode: .default, options: .mixWithOthers)
            return true
        } catch {
            Self.logger.error(
                "the key tone audio category was not set: \((error as NSError).code, privacy: .public)"
            )
            return false
        }
    }

    private func player(for key: Character, tone: DTMFTone) -> AVAudioPlayer? {
        if let player = players[key] {
            return player
        }
        do {
            let player = try AVAudioPlayer(data: tone.wav(), fileTypeHint: AVFileType.wav.rawValue)
            player.delegate = self
            player.prepareToPlay()
            players[key] = player
            return player
        } catch {
            Self.logger.error(
                "a key tone could not be prepared: \((error as NSError).code, privacy: .public)")
            return nil
        }
    }
}
