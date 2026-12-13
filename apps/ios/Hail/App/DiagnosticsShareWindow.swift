import UIKit

@MainActor
final class DiagnosticsShareSession {
    let file: URL
    private let exporter: any DiagnosticsExporting
    private var report: (@MainActor (DiagnosticsSharePresenter.Result) -> Void)?
    private var done = false

    init(
        file: URL, exporter: any DiagnosticsExporting,
        report: @escaping @MainActor (DiagnosticsSharePresenter.Result) -> Void
    ) {
        self.file = file
        self.exporter = exporter
        self.report = report
    }

    func detach() {
        report = nil
    }

    func complete(_ result: DiagnosticsSharePresenter.Result) {
        guard !done else {
            return
        }
        done = true
        exporter.discard(file)
        let report = report
        self.report = nil
        report?(result)
    }
}

@MainActor
final class DiagnosticsShareWindow {
    private static var active: DiagnosticsShareWindow?

    private let window: UIWindow
    private let controller = UIViewController()
    private weak var previousKey: UIWindow?
    private let session: DiagnosticsShareSession

    private init(session: DiagnosticsShareSession, scene: UIWindowScene) {
        self.session = session
        previousKey = scene.keyWindow
        window = UIWindow(windowScene: scene)
        window.windowLevel = .alert
        window.backgroundColor = .clear
        window.rootViewController = controller
    }

    static func present(_ session: DiagnosticsShareSession, in scene: UIWindowScene) -> Bool {
        guard active == nil else {
            return false
        }
        let host = DiagnosticsShareWindow(session: session, scene: scene)
        active = host
        host.show()
        return true
    }

    private func show() {
        window.makeKeyAndVisible()
        let activity = UIActivityViewController(
            activityItems: [session.file], applicationActivities: nil)
        activity.completionWithItemsHandler = { [weak self] _, completed, _, _ in
            self?.finish(completed ? .completed : .cancelled)
        }
        activity.popoverPresentationController?.sourceView = controller.view
        activity.popoverPresentationController?.sourceRect = controller.view.bounds
        controller.present(activity, animated: true)
    }

    private func finish(_ result: DiagnosticsSharePresenter.Result) {
        window.isHidden = true
        window.rootViewController = nil
        previousKey?.makeKey()
        if Self.active === self {
            Self.active = nil
        }
        session.complete(result)
    }
}
