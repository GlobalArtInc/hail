import HailModel
import Observation
import SwiftUI

@MainActor
@Observable
final class CallPlacer {
    var failed = false
    private(set) var dialing = false

    func place(using actions: any CallActions, accountId: String, target: String) {
        guard !dialing else {
            return
        }
        dialing = true
        failed = false
        Task {
            do throws(CoreFailure) {
                try await actions.dial(accountId: accountId, target: target)
            } catch {
                LookupLog.logger.error("dial failed: \(error.logCode, privacy: .public)")
                failed = true
            }
            dialing = false
        }
    }
}

extension View {
    func dialFailedAlert(_ placer: CallPlacer) -> some View {
        alert(
            L10n.string("ios.error.command_failed.title"),
            isPresented: Bindable(placer).failed
        ) {
            Button(L10n.string("ios.contact.dismiss"), role: .cancel) {}
        } message: {
            Text(L10n.string("ios.error.command_failed.body"))
        }
    }
}
