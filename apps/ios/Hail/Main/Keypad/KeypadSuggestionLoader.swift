import Foundation
import HailModel
import Observation
import os

@MainActor
@Observable
final class KeypadSuggestionLoader {
    private(set) var rows: [KeypadSuggestion] = []
    private(set) var loadedDigits: String?
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var inFlight = false
    @ObservationIgnored private let store: Store
    @ObservationIgnored private let debounce: Duration
    private static let directoryMinimum = 2
    private static let logger = Logger(subsystem: CoreLog.subsystem, category: "keypad")

    init(store: Store, debounce: Duration = .milliseconds(250)) {
        self.store = store
        self.debounce = debounce
    }

    func refresh(digits: String) {
        task?.cancel()
        inFlight = true
        task = Task { [debounce] in
            if !digits.isEmpty {
                do {
                    try await Task.sleep(for: debounce)
                } catch {
                    return
                }
            }
            let history = await loadHistory(digits: digits)
            let directory = await loadDirectory(digits: digits)
            guard !Task.isCancelled else {
                return
            }
            inFlight = false
            guard let history, let directory else {
                rows = []
                loadedDigits = nil
                return
            }
            rows = KeypadSuggestions.build(digits: digits, directory: directory, history: history)
            loadedDigits = digits
        }
    }

    func resume(digits: String) {
        if task == nil && inFlight {
            refresh(digits: digits)
        }
    }

    func cancel() {
        task?.cancel()
        task = nil
    }

    private func loadHistory(digits: String) async -> [WireHistoryEntry]? {
        do {
            let value = try await store.execute(
                .historyPage(search: digits.isEmpty ? nil : digits))
            return try value.decoded(as: WireHistoryPage.self).entries
        } catch {
            Self.logger.error("history lookup failed: \(Self.describe(error), privacy: .public)")
            return nil
        }
    }

    private func loadDirectory(digits: String) async -> [WireDirectoryEntry]? {
        guard digits.count >= Self.directoryMinimum else {
            return []
        }
        do {
            let value = try await store.execute(.directorySearch(text: digits, limit: 10))
            switch try value.decoded(as: WireDirectoryResult.self) {
            case .page(let page): return page.entries
            case .rateLimited, .unavailable, .superseded: return []
            case .unknown(let status):
                Self.logger.error("directory answered with status \(status, privacy: .public)")
                return nil
            }
        } catch let failure as CoreFailure where failure == .code(.notSignedIn) {
            return []
        } catch {
            Self.logger.error("directory lookup failed: \(Self.describe(error), privacy: .public)")
            return nil
        }
    }

    private static func describe(_ error: any Error) -> String {
        if let failure = error as? CoreFailure {
            return failure.logCode
        }
        return "decode"
    }
}
