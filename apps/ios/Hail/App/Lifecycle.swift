import HailModel
import SwiftUI
import UIKit
import os

extension WireLifecyclePhase {
    init?(scenePhase: ScenePhase) {
        switch scenePhase {
        case .active:
            self = .foreground
        case .background:
            self = .background
        case .inactive:
            return nil
        @unknown default:
            return nil
        }
    }
}

struct LifecycleSignals: Equatable {
    let running: Bool
    let calling: Bool
    let settingUpCall: Bool
    let holdingLines: Bool

    init(_ state: WireState?, settingUpCall: Bool) {
        running = state?.core.status == .running
        self.settingUpCall = settingUpCall
        calling = settingUpCall || !(state?.calls.isEmpty ?? true)
        holdingLines = state?.accounts.contains { $0.status == .registered } ?? false
    }
}

@MainActor
final class LifecycleReporter {
    private var gate = LifecycleGate()
    private var release: BackgroundTask?

    private static let releaseWait = Duration.seconds(5)
    private static let logger = Logger(subsystem: CoreLog.subsystem, category: "app")

    func changed(to scenePhase: ScenePhase, store: Store, settingUpCall: Bool) {
        guard let phase = WireLifecyclePhase(scenePhase: scenePhase) else {
            return
        }
        if phase == .foreground {
            endRelease()
        }
        let now = gate.sceneChanged(to: phase, settingUpCall: settingUpCall)
        if now == nil {
            Self.logger.notice("the background phase waits for the call being set up")
        }
        deliver(now, to: store)
    }

    func observed(_ signals: LifecycleSignals, after previous: LifecycleSignals, store: Store) {
        deliver(gate.setupChanged(signals.settingUpCall), to: store)
        if signals.running, !previous.running {
            deliver(gate.coreStarted(), to: store)
        }
        if previous.calling, !signals.calling, signals.holdingLines, gate.desired == .background {
            holdRelease()
        }
        if !signals.holdingLines {
            endRelease()
        }
    }

    private func holdRelease() {
        guard release == nil else {
            return
        }
        let task = BackgroundTask()
        task.begin()
        release = task
        Task { [weak self] in
            do {
                try await Task.sleep(for: Self.releaseWait)
            } catch {
                Self.logger.debug("the wait for the deferred release was cancelled")
            }
            task.end()
            self?.forget(task)
        }
    }

    private func endRelease() {
        release?.end()
        release = nil
    }

    private func forget(_ task: BackgroundTask) {
        if release === task {
            release = nil
        }
    }

    private func deliver(_ phase: WireLifecyclePhase?, to store: Store) {
        guard let phase else {
            return
        }
        send(phase, to: store)
    }

    private func send(_ phase: WireLifecyclePhase, to store: Store) {
        let task = BackgroundTask()
        if phase == .background {
            task.begin()
        }
        Task {
            do throws(CoreFailure) {
                _ = try await store.execute(.appLifecycle(phase: phase))
            } catch {
                Self.logger.error(
                    "the core did not take the \(phase.wireValue, privacy: .public) phase: \(error.logCode, privacy: .public)"
                )
            }
            task.end()
            deliver(gate.sent(phase), to: store)
        }
    }
}

@MainActor
private final class BackgroundTask {
    private var identifier = UIBackgroundTaskIdentifier.invalid

    func begin() {
        identifier = UIApplication.shared.beginBackgroundTask(withName: "hail.lifecycle") {
            [weak self] in
            self?.end()
        }
    }

    func end() {
        guard identifier != .invalid else {
            return
        }
        UIApplication.shared.endBackgroundTask(identifier)
        identifier = .invalid
    }
}

private struct LifecycleReporting: ViewModifier {
    let store: Store
    let calls: any CallActions
    @State private var reporter = LifecycleReporter()
    @Environment(\.scenePhase) private var scenePhase

    func body(content: Content) -> some View {
        content
            .onChange(of: scenePhase) { _, phase in
                reporter.changed(to: phase, store: store, settingUpCall: calls.settingUpCall)
            }
            .onChange(of: LifecycleSignals(store.state, settingUpCall: calls.settingUpCall)) {
                previous, current in
                reporter.observed(current, after: previous, store: store)
            }
    }
}

extension View {
    func reportsLifecycle(to store: Store, calls: any CallActions) -> some View {
        modifier(LifecycleReporting(store: store, calls: calls))
    }
}
