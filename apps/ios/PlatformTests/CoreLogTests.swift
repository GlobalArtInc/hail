import Observation
import Testing
import os

struct CoreLogTests {
    private func record(_ level: String, _ text: String) -> String {
        "2026-12-13T09:41:07.118204Z \(level) hail_ffi::core: \(text)"
    }

    @Test func onlyWarningsAndErrorsAreKept() {
        let log = CoreLog()
        log.write(record: record(" INFO", "starting"))
        log.write(record: record("DEBUG", "detail"))
        log.write(record: record(" INFO", "text with  WARN  and  ERROR  inside"))
        log.write(record: record(" WARN", "slow"))
        log.write(record: record("ERROR", "broken"))
        log.write(record: "hail-ffi: 3 log records were dropped because the log queue was full")
        #expect(
            log.lines == [
                record(" WARN", "slow"),
                record("ERROR", "broken"),
                "hail-ffi: 3 log records were dropped because the log queue was full",
            ])
    }

    @Test func theLastThirtyRecordsAreKeptOldestFirst() {
        let log = CoreLog()
        for number in 1...(CoreLog.keptRecords + 5) {
            log.write(record: record(" WARN", "number \(number)"))
        }
        let lines = log.lines
        #expect(lines.count == CoreLog.keptRecords)
        #expect(lines.first == record(" WARN", "number 6"))
        #expect(lines.last == record(" WARN", "number 35"))
    }

    @Test func aLongRecordIsCut() {
        let log = CoreLog()
        let long = record("ERROR", String(repeating: "x", count: 1000))
        log.write(record: long)
        #expect(log.lines == [String(long.prefix(CoreLog.keptCharacters))])
    }

    @Test func aKeptRecordNotifiesObservers() {
        let log = CoreLog()
        let changes = OSAllocatedUnfairLock(initialState: 0)
        withObservationTracking {
            _ = log.lines
        } onChange: {
            changes.withLock { $0 += 1 }
        }
        log.write(record: record(" INFO", "ignored"))
        #expect(changes.withLock { $0 } == 0)
        log.write(record: record(" WARN", "slow"))
        #expect(changes.withLock { $0 } == 1)
    }
}
