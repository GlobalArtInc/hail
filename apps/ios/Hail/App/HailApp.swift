import SwiftUI

@main
struct HailApp: App {
    @State private var model = AppModel.launch()

    var body: some Scene {
        WindowGroup {
            Group {
                if let model {
                    RootView(model: model)
                        .task { await model.start() }
                } else {
                    PlaceholderView()
                }
            }
            .tint(Color(.accent))
            .dynamicTypeSize(...DynamicTypeSize.accessibility2)
        }
    }
}
