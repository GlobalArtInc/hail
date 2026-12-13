import AuthenticationServices
import Foundation
import HailCoreFFI
import UIKit
import os

final class BrowserAuth: SignInBrowser, Sendable {
    private static let logger = Logger(subsystem: CoreLog.subsystem, category: "browser")
    private static let webSchemes: Set<String> = ["https", "http"]

    private let handler = OSAllocatedUnfairLock<BrowserFinish.Handler?>(initialState: nil)
    private let sheet = BrowserSheet()

    func connect(_ handler: @escaping BrowserFinish.Handler) {
        self.handler.withLock { $0 = handler }
    }

    func launch(url: String, callbackScheme: String) -> Bool {
        guard let target = URL(string: url), let scheme = target.scheme?.lowercased(),
            Self.webSchemes.contains(scheme), !callbackScheme.isEmpty
        else {
            Self.logger.error("the sign-in page address is not a web address")
            return false
        }
        let report: @Sendable (BrowserFinish) -> Void = { [weak self] finish in
            self?.report(finish)
        }
        let sheet = self.sheet
        if Thread.isMainThread {
            return MainActor.assumeIsolated {
                sheet.present(target, address: url, callbackScheme: callbackScheme, report: report)
            }
        }
        return DispatchQueue.main.sync {
            MainActor.assumeIsolated {
                sheet.present(target, address: url, callbackScheme: callbackScheme, report: report)
            }
        }
    }

    func close(url: String) {
        let sheet = self.sheet
        DispatchQueue.main.async {
            MainActor.assumeIsolated {
                sheet.close(url)
            }
        }
    }

    private func report(_ finish: BrowserFinish) {
        guard let handler = handler.withLock({ $0 }) else {
            Self.logger.error("the sign-in sheet finished before the core was connected")
            return
        }
        Task.detached {
            await handler(finish)
        }
    }
}

@MainActor
final class BrowserSheet {
    private enum Completion: Sendable {
        case callback(String)
        case cancelled
        case failed(domain: String, code: Int)
    }

    private static let logger = Logger(subsystem: CoreLog.subsystem, category: "browser")

    private var attempt: UInt64 = 0
    private var running: ASWebAuthenticationSession?
    private var presenter: BrowserPresenter?
    private var address: String?

    nonisolated init() {}

    func present(
        _ target: URL, address: String, callbackScheme: String,
        report: @escaping @Sendable (BrowserFinish) -> Void
    ) -> Bool {
        if let stale = clear() {
            Self.logger.error("a sign-in sheet was still open; it is closed")
            stale.cancel()
        }
        guard let anchor = BrowserPresenter.foregroundWindow() else {
            Self.logger.error("there is no foreground window for the sign-in sheet")
            return false
        }
        attempt &+= 1
        let current = attempt
        let session = ASWebAuthenticationSession(
            url: target, callbackURLScheme: callbackScheme
        ) { @Sendable [weak self] url, error in
            let completion = Self.completion(url: url, error: error)
            Task { @MainActor in
                self?.finished(current, completion, report: report)
            }
        }
        let presenter = BrowserPresenter(fallback: anchor)
        session.presentationContextProvider = presenter
        session.prefersEphemeralWebBrowserSession = true
        running = session
        self.presenter = presenter
        self.address = address
        guard session.start() else {
            Self.logger.error("the sign-in sheet did not start")
            clear()
            return false
        }
        return true
    }

    func close(_ address: String) {
        guard self.address == address, let session = clear() else {
            return
        }
        Self.logger.info("the core stopped waiting for the sign-in sheet; it is closed")
        session.cancel()
    }

    @discardableResult
    private func clear() -> ASWebAuthenticationSession? {
        let session = running
        running = nil
        presenter = nil
        address = nil
        return session
    }

    private nonisolated static func completion(url: URL?, error: (any Error)?) -> Completion {
        if let url {
            return .callback(url.absoluteString)
        }
        let reason = error.map { $0 as NSError }
        if reason?.domain == ASWebAuthenticationSessionError.errorDomain,
            reason?.code == ASWebAuthenticationSessionError.Code.canceledLogin.rawValue
        {
            return .cancelled
        }
        return .failed(domain: reason?.domain ?? "none", code: reason?.code ?? 0)
    }

    private func finished(
        _ number: UInt64, _ completion: Completion,
        report: @Sendable (BrowserFinish) -> Void
    ) {
        guard number == attempt, clear() != nil else {
            return
        }
        switch completion {
        case .callback(let url):
            report(.callback(url))
        case .cancelled:
            report(.cancelled)
        case .failed(let domain, let code):
            Self.logger.error(
                "the sign-in sheet failed: \(domain, privacy: .public) \(code, privacy: .public)")
            report(.failed)
        }
    }
}

@MainActor
final class BrowserPresenter: NSObject, ASWebAuthenticationPresentationContextProviding {
    private let fallback: UIWindow

    init(fallback: UIWindow) {
        self.fallback = fallback
    }

    static func foregroundWindow() -> UIWindow? {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let scene =
            scenes.first { $0.activationState == .foregroundActive }
            ?? scenes.first { $0.activationState == .foregroundInactive }
        return scene?.keyWindow
    }

    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        Self.foregroundWindow() ?? fallback
    }
}
