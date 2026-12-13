import SwiftUI

@main
struct HailApp: App {
    @State private var model = AppModel.launch()

    var body: some Scene {
        WindowGroup {
            RootView(model: model)
                .task { await model.start() }
                .tint(Color(.accent))
                .dynamicTypeSize(...DynamicTypeSize.accessibility2)
        }
    }
}
