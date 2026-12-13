import Foundation
import HailModel
import Testing

private func toneCall(_ id: String, answered: UInt64?) -> WireCall {
    WireCall(
        id: id, line: 1, accountId: "a1", direction: .outgoing, peer: "sip:3012@pbx.example.com",
        displayName: nil, phase: .established, media: .live, remoteHold: false, muted: false,
        ending: false, startedAtMs: 0, answeredAtMs: answered,
        transfer: WireTransfer(kind: .noTransfer, stage: nil, consultId: nil), consultFor: nil,
        transferRequest: nil)
}

struct DTMFToneTests {
    @Test(arguments: [
        ("1", 697.0, 1209.0), ("2", 697, 1336), ("3", 697, 1477),
        ("4", 770, 1209), ("5", 770, 1336), ("6", 770, 1477),
        ("7", 852, 1209), ("8", 852, 1336), ("9", 852, 1477),
        ("*", 941, 1209), ("0", 941, 1336), ("#", 941, 1477),
    ])
    func eachKeyHasItsPair(key: String, low: Double, high: Double) throws {
        let tone = try #require(key.first.flatMap(DTMFTone.init(key:)))
        #expect(tone.low == low)
        #expect(tone.high == high)
    }

    @Test(arguments: ["+", "A", " "])
    func otherKeysHaveNoTone(key: String) throws {
        let character = try #require(key.first)
        #expect(DTMFTone(key: character) == nil)
    }

    @Test func theWaveIsShortFadedAndNotClipped() throws {
        let tone = try #require(DTMFTone(key: "5"))
        let data = tone.wav()
        let bytes = [UInt8](data)
        let sampleCount = DTMFTone.sampleRate * 120 / 1000
        #expect(bytes.count == 44 + sampleCount * 2)
        #expect(String(decoding: bytes[0..<4], as: UTF8.self) == "RIFF")
        #expect(String(decoding: bytes[8..<16], as: UTF8.self) == "WAVEfmt ")
        #expect(String(decoding: bytes[36..<40], as: UTF8.self) == "data")
        #expect(word(bytes, at: 22, size: 2) == 1)
        #expect(word(bytes, at: 24, size: 4) == UInt32(DTMFTone.sampleRate))
        #expect(word(bytes, at: 34, size: 2) == 16)
        #expect(word(bytes, at: 40, size: 4) == UInt32(sampleCount * 2))

        let samples = stride(from: 44, to: bytes.count, by: 2).map { index in
            Double(Int16(bitPattern: UInt16(word(bytes, at: index, size: 2)))) / Double(Int16.max)
        }
        let peak = samples.map(abs).max() ?? 0
        #expect(peak > 0.2)
        #expect(peak < 1.0)
        #expect(abs(samples[0]) < 0.01)
        #expect(abs(samples[samples.count - 1]) < 0.01)
    }

    @Test func theContextFollowsTheCalls() {
        #expect(KeyToneContext(calls: []) == .idle)
        #expect(KeyToneContext(calls: [toneCall("c1", answered: nil)]) == .callPending)
        #expect(
            KeyToneContext(calls: [toneCall("c1", answered: nil), toneCall("c2", answered: 1_000)])
                == .inCall)
    }

    private func word(_ bytes: [UInt8], at offset: Int, size: Int) -> UInt32 {
        (0..<size).reduce(UInt32(0)) { value, index in
            value | UInt32(bytes[offset + index]) << (8 * index)
        }
    }
}
