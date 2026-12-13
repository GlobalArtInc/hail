import Foundation

struct DTMFTone: Equatable, Sendable {
    static let sampleRate = 16000
    static let durationSeconds = 0.12
    static let fadeSeconds = 0.015
    static let gain = 0.15

    private static let rows: [Double] = [697, 770, 852, 941]
    private static let columns: [Double] = [1209, 1336, 1477]
    private static let layout: [[Character]] = [
        ["1", "2", "3"], ["4", "5", "6"], ["7", "8", "9"], ["*", "0", "#"],
    ]

    let low: Double
    let high: Double

    init?(key: Character) {
        for (row, keys) in Self.layout.enumerated() {
            if let column = keys.firstIndex(of: key) {
                low = Self.rows[row]
                high = Self.columns[column]
                return
            }
        }
        return nil
    }

    static var sampleCount: Int {
        Int((Double(sampleRate) * durationSeconds).rounded())
    }

    func samples() -> [Int16] {
        let count = Self.sampleCount
        let fadeLength = Double(Self.sampleRate) * Self.fadeSeconds
        let rate = Double(Self.sampleRate)
        return (0..<count).map { index in
            let edge = Double(min(index, count - 1 - index))
            let envelope = min(1, edge / fadeLength)
            let time = Double(index) / rate
            let value =
                Self.gain * (sin(2 * Double.pi * low * time) + sin(2 * Double.pi * high * time))
            return Int16((value * envelope * Double(Int16.max)).rounded())
        }
    }

    func wav() -> Data {
        let samples = samples()
        let byteCount = UInt32(samples.count * MemoryLayout<Int16>.size)
        var data = Data()
        data.append(contentsOf: Array("RIFF".utf8))
        Self.append(36 + byteCount, to: &data)
        data.append(contentsOf: Array("WAVEfmt ".utf8))
        Self.append(UInt32(16), to: &data)
        Self.append(UInt16(1), to: &data)
        Self.append(UInt16(1), to: &data)
        Self.append(UInt32(Self.sampleRate), to: &data)
        Self.append(UInt32(Self.sampleRate * MemoryLayout<Int16>.size), to: &data)
        Self.append(UInt16(MemoryLayout<Int16>.size), to: &data)
        Self.append(UInt16(16), to: &data)
        data.append(contentsOf: Array("data".utf8))
        Self.append(byteCount, to: &data)
        for sample in samples {
            Self.append(sample, to: &data)
        }
        return data
    }

    private static func append<Value: FixedWidthInteger>(_ value: Value, to data: inout Data) {
        withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) }
    }
}
