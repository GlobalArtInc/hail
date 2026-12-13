import Foundation
import HailCoreFFI
import Observation
import os

final class CoreLog: LogWriter, Observable, Sendable {
    static let subsystem = "dev.globalart.hail"
    static let keptRecords = 30
    static let keptCharacters = 400

    private static let levels = [" TRACE ", " DEBUG ", " INFO ", " WARN ", " ERROR "]
    private static let notePrefix = "hail-ffi: "

    private let logger = Logger(subsystem: CoreLog.subsystem, category: "core")
    private let kept = OSAllocatedUnfairLock(initialState: [String]())
    private let registrar = ObservationRegistrar()

    func write(record: String) {
        let failed = record.contains(" ERROR ")
        #if DEBUG
            if failed {
                logger.error("\(record, privacy: .public)")
            } else {
                logger.notice("\(record, privacy: .public)")
            }
        #else
            if failed {
                logger.error("\(record, privacy: .private)")
            } else {
                logger.notice("\(record, privacy: .private)")
            }
        #endif
        guard Self.isDiagnostic(record) else {
            return
        }
        let line = String(record.prefix(Self.keptCharacters))
        registrar.withMutation(of: self, keyPath: \.lines) {
            kept.withLock { lines in
                lines.append(line)
                if lines.count > Self.keptRecords {
                    lines.removeFirst(lines.count - Self.keptRecords)
                }
            }
        }
    }

    var lines: [String] {
        registrar.access(self, keyPath: \.lines)
        return kept.withLock { $0 }
    }

    private static func isDiagnostic(_ record: String) -> Bool {
        var earliest: (level: String, at: String.Index)?
        for level in levels {
            guard let found = record.range(of: level) else {
                continue
            }
            if earliest.map({ found.lowerBound < $0.at }) ?? true {
                earliest = (level, found.lowerBound)
            }
        }
        if let earliest {
            return earliest.level == " WARN " || earliest.level == " ERROR "
        }
        return record.hasPrefix(notePrefix)
    }
}
