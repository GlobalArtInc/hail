import SwiftUI

@main
struct HailApp: App {
    @State private var model = AppModel.launch()

    var body: some Scene {
        WindowGroup {
            RootView(model: model)
                .task { await model.start() }
                .reportsLifecycle(to: model.store, calls: model.callActions)
                .tint(Color(.accent))
                .dynamicTypeSize(...DynamicTypeSize.accessibility2)
        }
    }
}
