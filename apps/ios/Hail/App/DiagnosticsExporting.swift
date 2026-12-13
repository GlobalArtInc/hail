import Foundation
import HailModel
import SwiftUI

@MainActor
protocol DiagnosticsExporting: AnyObject {
    func export() async throws(CoreFailure) -> URL
    func discard(_ url: URL)
}

extension EnvironmentValues {
    @Entry var diagnostics: any DiagnosticsExporting = UnavailableDiagnostics()
}
