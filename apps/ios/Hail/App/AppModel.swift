import Foundation
import HailModel
import Observation
import os

@MainActor
@Observable
final class AppModel {
    let store: Store
    let callActions: any CallActions
    let audioRoutes: any AudioRouteControlling
    let diagnostics: any DiagnosticsExporting
    let keyTones: any KeyTones
    let avatars: any AvatarProviding
    let signIn: SignInModel
    let coreLog: CoreLog
    private(set) var setup = SetupGate()
    var initialTab = MainTab.keypad
    var opensSettings = false

    init(
        backend: any CoreBackend, coreLog: CoreLog = CoreLog(),
        continueDelay: Duration = .seconds(10),
        audioRoutes: any AudioRouteControlling = UnavailableAudioRoutes(),
        diagnostics: any DiagnosticsExporting = UnavailableDiagnostics(),
        keyTones: (Store) -> any KeyTones = { _ in SilentKeyTones() },
        avatars: any AvatarProviding = NoAvatars(),
        callActions: (Store) -> any CallActions
    ) {
        self.coreLog = coreLog
        self.continueDelay = continueDelay
        let store = Store(backend: backend)
        self.store = store
        self.callActions = callActions(store)
        self.audioRoutes = audioRoutes
        self.diagnostics = diagnostics
        self.keyTones = keyTones(store)
        self.avatars = avatars
        self.signIn = SignInModel(store: store)
    }

    @ObservationIgnored private var continueTimer: Task<Void, Never>?
    @ObservationIgnored private let continueDelay: Duration

    private static let logger = Logger(subsystem: CoreLog.subsystem, category: "app")

    static func launch() -> AppModel {
        #if DEBUG
            if let mock = MockLaunch.model(arguments: ProcessInfo.processInfo.arguments) {
                return mock
            }
        #endif
        let coreLog = CoreLog()
        let backend = RustBackend(browser: BrowserAuth(), log: coreLog)
        let audioRoutes = AudioRoutes()
        return AppModel(
            backend: backend, coreLog: coreLog, audioRoutes: audioRoutes,
            diagnostics: DiagnosticsShare(archiver: backend),
            keyTones: { store in
                KeyTonePlayer { KeyToneContext(calls: store.state?.calls ?? []) }
            },
            avatars: CoreAvatars(source: backend)
        ) {
            CallKitCallActions(store: $0, audioRoutes: audioRoutes)
        }
    }

    func start() async {
        do {
            try await store.start()
        } catch {
            Self.logger.error("the core did not start: \(error.logCode, privacy: .public)")
        }
    }

    func observe(_ state: WireState?) {
        guard let state else {
            return
        }
        signIn.rememberScheme(of: state.signIn)
        if state.session.kind == .noSession {
            Task { await avatars.reset() }
        }
        let wasActive = setup.isActive
        setup.observe(state)
        if setup.isActive && !wasActive {
            armContinueTimer()
        } else if !setup.isActive {
            continueTimer?.cancel()
            continueTimer = nil
        }
    }

    func continueSetup() {
        setup.continueTapped()
        continueTimer?.cancel()
        continueTimer = nil
    }

    private func armContinueTimer() {
        continueTimer?.cancel()
        continueTimer = Task { [continueDelay] in
            do {
                try await Task.sleep(for: continueDelay)
            } catch {
                return
            }
            setup.allowContinue()
        }
    }

    func signOut() {
        signIn.signOut()
    }
}
