import Foundation
import HailModel

@MainActor
final class UnavailableDiagnostics: DiagnosticsExporting {
    nonisolated init() {}

    func export() async throws(CoreFailure) -> URL {
        throw CoreFailure.code(.unavailable)
    }

    func discard(_ url: URL) {}
}
