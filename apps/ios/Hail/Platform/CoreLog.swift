import HailCoreFFI
import os

final class CoreLog: LogWriter, Sendable {
    static let subsystem = "dev.globalart.hail"

    private let logger = Logger(subsystem: CoreLog.subsystem, category: "core")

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
    }
}
