import AVKit
import SwiftUI

struct RoutePickerView: UIViewRepresentable {
    func makeUIView(context: Context) -> AVRoutePickerView {
        let picker = AVRoutePickerView()
        picker.prioritizesVideoDevices = false
        picker.tintColor = UIColor(resource: .text)
        picker.activeTintColor = UIColor(resource: .accent)
        return picker
    }

    func updateUIView(_ picker: AVRoutePickerView, context: Context) {}
}
