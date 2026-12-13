import SwiftUI
import UIKit

@MainActor
private final class EdgeSwipeDelegate: NSObject, UIGestureRecognizerDelegate {
    static let shared = EdgeSwipeDelegate()
    weak var navigation: UINavigationController?

    func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
        (navigation?.viewControllers.count ?? 0) > 1
    }
}

private struct EdgeSwipeAnchor: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> AnchorController {
        AnchorController()
    }

    func updateUIViewController(_ controller: AnchorController, context: Context) {}

    final class AnchorController: UIViewController {
        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            guard let navigation = navigationController,
                let gesture = navigation.interactivePopGestureRecognizer
            else {
                return
            }
            EdgeSwipeDelegate.shared.navigation = navigation
            gesture.delegate = EdgeSwipeDelegate.shared
            gesture.isEnabled = true
        }
    }
}

extension View {
    func edgeSwipeBack() -> some View {
        background { EdgeSwipeAnchor().frame(width: 0, height: 0) }
    }
}
