import SwiftUI

struct PermissionGate<Content: View>: View {
    let model: MicrophonePermissionModel
    @ViewBuilder let content: Content
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        Group {
            switch model.flow.step {
            case .prompt:
                MicrophoneScreen(model: model)
            case .denied:
                MicrophoneDeniedScreen(model: model)
            case .finished:
                content
            }
        }
        .onChange(of: scenePhase) {
            if scenePhase == .active {
                model.refresh()
            }
        }
    }
}
