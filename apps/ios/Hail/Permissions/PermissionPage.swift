import SwiftUI

struct PermissionPage<Content: View>: View {
    let background: Color
    @ViewBuilder let content: Content

    var body: some View {
        GeometryReader { proxy in
            ScrollingPage {
                content
                    .padding(.bottom, proxy.safeAreaInsets.bottom > 0 ? 0 : 16)
            }
        }
        .background(background)
    }
}
