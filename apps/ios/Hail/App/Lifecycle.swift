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
    let holdingLines: Bool

    init(_ state: WireState?) {
        running = state?.core.status == .running
        calling = !(state?.calls.isEmpty ?? true)
        holdingLines = state?.accounts.contains { $0.status == .registered } ?? false
    }
}

@MainActor
final class LifecycleReporter {
    private var desired: WireLifecyclePhase?
    private var release: BackgroundTask?

    private static let releaseWait = Duration.seconds(5)
    private static let logger = Logger(subsystem: CoreLog.subsystem, category: "app")

    func changed(to scenePhase: ScenePhase, store: Store) {
        guard let phase = WireLifecyclePhase(scenePhase: scenePhase) else {
            return
        }
        desired = phase
        if phase == .foreground {
            endRelease()
        }
        send(phase, to: store)
    }

    func observed(_ signals: LifecycleSignals, after previous: LifecycleSignals, store: Store) {
        if signals.running, !previous.running, let desired {
            send(desired, to: store)
        }
        if previous.calling, !signals.calling, signals.holdingLines, desired == .background {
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
            if let desired, desired != phase {
                send(desired, to: store)
            }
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
    @State private var reporter = LifecycleReporter()
    @Environment(\.scenePhase) private var scenePhase

    func body(content: Content) -> some View {
        content
            .onChange(of: scenePhase) { _, phase in
                reporter.changed(to: phase, store: store)
            }
            .onChange(of: LifecycleSignals(store.state)) { previous, current in
                reporter.observed(current, after: previous, store: store)
            }
    }
}

extension View {
    func reportsLifecycle(to store: Store) -> some View {
        modifier(LifecycleReporting(store: store))
    }
}
