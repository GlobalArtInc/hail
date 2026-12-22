import SwiftUI
import UIKit

private struct KeyboardAvoiding: ViewModifier {
    @State private var keyboardTop: CGFloat?
    @State private var duration: Double = 0.25
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private func overlap(in proxy: GeometryProxy) -> CGFloat {
        guard let keyboardTop else {
            return 0
        }
        return max(0, proxy.frame(in: .global).maxY - keyboardTop)
    }

    func body(content: Content) -> some View {
        GeometryReader { proxy in
            let overlap = overlap(in: proxy)
            content
                .frame(width: proxy.size.width, height: max(0, proxy.size.height - overlap))
                .animation(reduceMotion ? nil : .easeOut(duration: duration), value: overlap)
        }
        .onReceive(
            NotificationCenter.default.publisher(
                for: UIResponder.keyboardWillChangeFrameNotification)
        ) { notification in
            guard
                let frame = notification.userInfo?[UIResponder.keyboardFrameEndUserInfoKey]
                    as? CGRect
            else {
                return
            }
            if let value = notification.userInfo?[
                UIResponder.keyboardAnimationDurationUserInfoKey]
                as? Double
            {
                duration = value
            }
            keyboardTop = frame.minY
        }
        .onReceive(
            NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)
        ) { notification in
            if let value = notification.userInfo?[
                UIResponder.keyboardAnimationDurationUserInfoKey]
                as? Double
            {
                duration = value
            }
            keyboardTop = nil
        }
    }
}

extension View {
    func keyboardAvoiding() -> some View {
        modifier(KeyboardAvoiding())
    }
}
