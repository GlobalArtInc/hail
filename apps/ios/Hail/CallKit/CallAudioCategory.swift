import AVFoundation

enum CallAudioCategory {
    @MainActor
    static func prepare() {
        let session = AVAudioSession.sharedInstance()
        guard session.category != .playAndRecord || session.mode != .voiceChat else {
            return
        }
        do {
            try session.setCategory(.playAndRecord, mode: .voiceChat)
        } catch {
            CallKitReporting.logger.error(
                "the call audio category was not set: \((error as NSError).code, privacy: .public)")
        }
    }
}
