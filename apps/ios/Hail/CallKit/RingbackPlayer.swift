import AVFoundation
import Foundation

@MainActor
final class RingbackPlayer {
    private static let sampleRate = 8000
    private static let frequency = 425.0
    private static let gain = 0.12
    private static let toneSeconds = 1.0
    private static let pauseSeconds = 4.0
    private static let fadeSeconds = 0.01

    private var player: AVAudioPlayer?
    private var wanted = false

    func update(wanted next: Bool) {
        guard next != wanted else {
            return
        }
        wanted = next
        if next {
            start()
        } else {
            halt()
        }
    }

    func stop() {
        wanted = false
        halt()
    }

    private func start() {
        do {
            let player =
                try self.player
                ?? AVAudioPlayer(data: Self.tone(), fileTypeHint: AVFileType.wav.rawValue)
            self.player = player
            player.numberOfLoops = -1
            player.currentTime = 0
            guard player.play() else {
                CallKitReporting.logger.error("the ringback did not start")
                return
            }
            CallKitReporting.logger.notice("ringback started")
        } catch {
            CallKitReporting.logger.error(
                "the ringback could not be prepared: \((error as NSError).code, privacy: .public)")
        }
    }

    private func halt() {
        guard let player else {
            return
        }
        let playing = player.isPlaying
        player.stop()
        if playing {
            CallKitReporting.logger.notice("ringback stopped")
        }
    }

    static func tone() -> Data {
        let total = Int(Double(sampleRate) * (toneSeconds + pauseSeconds))
        let toneLength = Int(Double(sampleRate) * toneSeconds)
        let fadeLength = Double(sampleRate) * fadeSeconds
        var samples = [Int16](repeating: 0, count: total)
        for index in 0..<toneLength {
            let edge = Double(min(index, toneLength - 1 - index))
            let envelope = min(1, edge / fadeLength)
            let phase = 2 * Double.pi * frequency * Double(index) / Double(sampleRate)
            samples[index] = Int16(sin(phase) * gain * envelope * Double(Int16.max))
        }
        let byteCount = UInt32(total * MemoryLayout<Int16>.size)
        var data = Data()
        data.append(contentsOf: Array("RIFF".utf8))
        append(36 + byteCount, to: &data)
        data.append(contentsOf: Array("WAVEfmt ".utf8))
        append(UInt32(16), to: &data)
        append(UInt16(1), to: &data)
        append(UInt16(1), to: &data)
        append(UInt32(sampleRate), to: &data)
        append(UInt32(sampleRate * MemoryLayout<Int16>.size), to: &data)
        append(UInt16(MemoryLayout<Int16>.size), to: &data)
        append(UInt16(16), to: &data)
        data.append(contentsOf: Array("data".utf8))
        append(byteCount, to: &data)
        for sample in samples {
            append(sample, to: &data)
        }
        return data
    }

    private static func append<Value: FixedWidthInteger>(_ value: Value, to data: inout Data) {
        withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) }
    }
}
