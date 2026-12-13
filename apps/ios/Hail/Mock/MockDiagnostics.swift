#if DEBUG
    import Foundation
    import HailModel
    import os

    @MainActor
    final class MockDiagnostics: DiagnosticsExporting {
        private static let logger = Logger(subsystem: CoreLog.subsystem, category: "diagnostics")

        func export() async throws(CoreFailure) -> URL {
            let url = FileManager.default.temporaryDirectory
                .appendingPathComponent("hail-diagnostics-\(UUID().uuidString).txt")
            do {
                try Data("Hail mock diagnostics\n".utf8).write(to: url, options: .atomic)
            } catch {
                throw CoreFailure.code(.failed)
            }
            return url
        }

        func discard(_ url: URL) {
            do {
                try FileManager.default.removeItem(at: url)
            } catch {
                Self.logger.error(
                    "the diagnostics file was not removed: \(error.localizedDescription, privacy: .private)"
                )
            }
        }
    }
#endif
