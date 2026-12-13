import Foundation
import Observation

@MainActor
@Observable
public final class StartWaits {
    public typealias Sleep = @Sendable (Duration) async throws -> Void

    public static let limit = Duration.seconds(20)
    public static let timedOut = StartOutcome.failed(
        .commandFailed(command: "call_dial", failure: .code(.unavailable)))

    private enum State {
        case requested
        case waiting(CheckedContinuation<StartOutcome, Never>)
        case settled(StartOutcome)
    }

    private struct Entry {
        var state: State
        var timer: Task<Void, Never>?
    }

    private var entries: [UUID: Entry] = [:]

    @ObservationIgnored private let limit: Duration
    @ObservationIgnored private let sleep: Sleep
    @ObservationIgnored public var expired: ((UUID) -> Void)?

    public init(
        limit: Duration = StartWaits.limit,
        sleep: @escaping Sleep = { try await Task.sleep(for: $0) }
    ) {
        self.limit = limit
        self.sleep = sleep
    }

    public var isEmpty: Bool {
        entries.isEmpty
    }

    public func isWaiting(_ call: UUID) -> Bool {
        guard case .waiting = entries[call]?.state else {
            return false
        }
        return true
    }

    public func begin(_ call: UUID) -> Bool {
        guard entries.isEmpty else {
            return false
        }
        let timer = Task { [weak self, limit, sleep] in
            do {
                try await sleep(limit)
            } catch {
                return
            }
            self?.expire(call)
        }
        entries[call] = Entry(state: .requested, timer: timer)
        return true
    }

    public func abandon(_ call: UUID) {
        guard let entry = entries.removeValue(forKey: call) else {
            return
        }
        entry.timer?.cancel()
        if case .waiting(let continuation) = entry.state {
            continuation.resume(returning: .ended)
        }
    }

    public func wait(_ call: UUID) async -> StartOutcome {
        guard let entry = entries[call] else {
            return .failed(.unknownCall(call))
        }
        switch entry.state {
        case .requested:
            return await withCheckedContinuation { continuation in
                entries[call]?.state = .waiting(continuation)
            }
        case .settled(let outcome):
            entries[call] = nil
            return outcome
        case .waiting:
            return .failed(.unknownCall(call))
        }
    }

    public func settle(_ call: UUID, _ outcome: StartOutcome) {
        guard var entry = entries[call] else {
            return
        }
        switch entry.state {
        case .requested:
            entry.timer?.cancel()
            entry.timer = nil
            entry.state = .settled(outcome)
            entries[call] = entry
        case .waiting(let continuation):
            entries[call] = nil
            entry.timer?.cancel()
            continuation.resume(returning: outcome)
        case .settled:
            return
        }
    }

    public func settleAll(_ outcome: StartOutcome) {
        for call in Array(entries.keys) {
            settle(call, outcome)
        }
    }

    private func expire(_ call: UUID) {
        guard let entry = entries[call] else {
            return
        }
        if case .settled = entry.state {
            return
        }
        settle(call, Self.timedOut)
        expired?(call)
    }
}
