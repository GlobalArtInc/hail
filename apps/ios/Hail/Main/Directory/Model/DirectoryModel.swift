import Foundation
import HailModel
import Observation

@MainActor
@Observable
final class DirectoryModel {
    enum Phase: Equatable {
        case idle
        case searching
        case results
        case noResults
        case rateLimited
        case unavailable
        case interrupted
        case failed
    }

    static let defaultRetrySeconds = 10
    static let maximumRetrySeconds = 300
    static let pageSize = 20

    var text: String
    private(set) var phase = Phase.idle
    private(set) var query = ""
    private(set) var entries: [WireDirectoryEntry] = []
    private(set) var nextCursor: String?
    private(set) var loadingMore = false
    private(set) var moreFailed = false
    private(set) var retryCountdown = 0

    @ObservationIgnored private let lookup: any LookupService
    @ObservationIgnored private let debounce: Duration
    @ObservationIgnored private var ticket = 0
    @ObservationIgnored private var pending: Task<Void, Never>?
    @ObservationIgnored private var countdown: Task<Void, Never>?

    init(
        lookup: any LookupService, initialText: String = "", debounce: Duration = .milliseconds(250)
    ) {
        self.lookup = lookup
        self.text = initialText
        self.debounce = debounce
    }

    var hasMore: Bool { nextCursor != nil }

    var canRetry: Bool { retryCountdown == 0 }

    func textChanged() {
        pending?.cancel()
        guard let normalised = DirectoryQuery.normalised(text) else {
            reset()
            return
        }
        if normalised == query, phase != .idle, phase != .failed {
            return
        }
        pending = Task { [debounce] in
            do {
                try await Task.sleep(for: debounce)
            } catch {
                return
            }
            await search(normalised)
        }
    }

    func retry() {
        pending?.cancel()
        guard let normalised = DirectoryQuery.normalised(text) else {
            reset()
            return
        }
        pending = Task {
            await search(normalised)
        }
    }

    func search(_ normalised: String) async {
        ticket += 1
        let mine = ticket
        stopCountdown()
        query = normalised
        phase = .searching
        entries = []
        nextCursor = nil
        loadingMore = false
        moreFailed = false
        do {
            let result = try await lookup.searchDirectory(text: normalised, cursor: nil)
            guard mine == ticket else {
                return
            }
            apply(result)
        } catch {
            guard mine == ticket else {
                return
            }
            LookupLog.logger.error("directory search failed: \(error.logCode, privacy: .public)")
            phase = .failed
        }
    }

    func loadMore() async {
        guard phase == .results, let cursor = nextCursor, !loadingMore else {
            return
        }
        loadingMore = true
        moreFailed = false
        let mine = ticket
        let asked = query
        do {
            let result = try await lookup.searchDirectory(text: asked, cursor: cursor)
            guard mine == ticket else {
                return
            }
            if case .page(let page) = result {
                let known = Set(entries.map(\.id))
                entries += page.entries.filter { !known.contains($0.id) }
                nextCursor = page.nextCursor
            } else {
                moreFailed = true
            }
        } catch {
            guard mine == ticket else {
                return
            }
            LookupLog.logger.error("directory more failed: \(error.logCode, privacy: .public)")
            moreFailed = true
        }
        loadingMore = false
    }

    func retryMore() async {
        moreFailed = false
        await loadMore()
    }

    func clear() {
        text = ""
        pending?.cancel()
        reset()
    }

    private func reset() {
        ticket += 1
        stopCountdown()
        query = ""
        entries = []
        nextCursor = nil
        loadingMore = false
        moreFailed = false
        phase = .idle
    }

    private func apply(_ result: WireDirectoryResult) {
        switch result {
        case .page(let page):
            entries = page.entries
            nextCursor = page.nextCursor
            phase = page.entries.isEmpty ? .noResults : .results
        case .rateLimited(let seconds):
            phase = .rateLimited
            startCountdown(Self.clamped(seconds))
        case .unavailable(let seconds):
            phase = .unavailable
            if let seconds {
                startCountdown(Self.clamped(seconds))
            }
        case .superseded:
            phase = .interrupted
        case .unknown(let status):
            LookupLog.logger.error("directory status unknown: \(status, privacy: .public)")
            phase = .failed
        }
    }

    static func clamped(_ seconds: Int?) -> Int {
        min(max(seconds ?? defaultRetrySeconds, 1), maximumRetrySeconds)
    }

    private func startCountdown(_ seconds: Int) {
        retryCountdown = seconds
        countdown = Task {
            while retryCountdown > 0 {
                do {
                    try await Task.sleep(for: .seconds(1))
                } catch {
                    return
                }
                retryCountdown -= 1
            }
        }
    }

    private func stopCountdown() {
        countdown?.cancel()
        countdown = nil
        retryCountdown = 0
    }
}
