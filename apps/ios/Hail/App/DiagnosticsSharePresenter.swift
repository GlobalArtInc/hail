import SwiftUI
import UIKit

struct DiagnosticsSharePresenter: UIViewControllerRepresentable {
    enum Result {
        case completed
        case cancelled
        case failed
    }

    let file: URL?
    let exporter: any DiagnosticsExporting
    let finished: @MainActor (Result) -> Void

    @MainActor
    final class Coordinator {
        private struct Shared {
            let url: URL
            let exporter: any DiagnosticsExporting
        }

        private(set) var current: URL?
        private var open: Shared?
        private weak var sheet: UIViewController?
        var finished: @MainActor (Result) -> Void = { _ in }

        func begin(_ file: URL, exporter: any DiagnosticsExporting) {
            current = file
            open = Shared(url: file, exporter: exporter)
        }

        func present(
            _ file: URL, exporter: any DiagnosticsExporting, from controller: UIViewController
        ) {
            begin(file, exporter: exporter)
            guard let view = controller.viewIfLoaded, view.window != nil,
                controller.presentedViewController == nil
            else {
                finishLater(.failed)
                return
            }
            let activity = UIActivityViewController(
                activityItems: [file], applicationActivities: nil)
            activity.completionWithItemsHandler = { [weak self] _, completed, _, _ in
                self?.finish(completed ? .completed : .cancelled)
            }
            activity.popoverPresentationController?.sourceView = view
            activity.popoverPresentationController?.sourceRect = view.bounds
            sheet = activity
            controller.present(activity, animated: true)
        }

        func finish(_ result: Result) {
            guard release() else {
                return
            }
            finished(result)
        }

        func close() {
            sheet?.dismiss(animated: false)
            finishLater(.cancelled)
        }

        private func finishLater(_ result: Result) {
            guard release() else {
                return
            }
            let finished = finished
            Task { finished(result) }
        }

        private func release() -> Bool {
            guard let shared = open else {
                return false
            }
            open = nil
            sheet = nil
            shared.exporter.discard(shared.url)
            return true
        }
    }

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeUIViewController(context: Context) -> UIViewController {
        UIViewController()
    }

    func updateUIViewController(_ controller: UIViewController, context: Context) {
        let coordinator = context.coordinator
        coordinator.finished = finished
        guard let file, coordinator.current != file else {
            return
        }
        coordinator.present(file, exporter: exporter, from: controller)
    }

    static func dismantleUIViewController(_ controller: UIViewController, coordinator: Coordinator)
    {
        coordinator.close()
    }
}
