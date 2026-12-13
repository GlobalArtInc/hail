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
        private var hosted: DiagnosticsShareSession?
        var finished: @MainActor (Result) -> Void = { _ in }

        func begin(_ file: URL, exporter: any DiagnosticsExporting) {
            current = file
            open = Shared(url: file, exporter: exporter)
        }

        func present(
            _ file: URL, exporter: any DiagnosticsExporting, from controller: UIViewController
        ) {
            begin(file, exporter: exporter)
            guard let scene = controller.viewIfLoaded?.window?.windowScene else {
                finishLater(.failed)
                return
            }
            let session = DiagnosticsShareSession(file: file, exporter: exporter) {
                [weak self] result in
                self?.hosted = nil
                self?.finished(result)
            }
            guard DiagnosticsShareWindow.present(session, in: scene) else {
                finishLater(.failed)
                return
            }
            open = nil
            hosted = session
        }

        func close() {
            if let hosted {
                hosted.detach()
                self.hosted = nil
                return
            }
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
