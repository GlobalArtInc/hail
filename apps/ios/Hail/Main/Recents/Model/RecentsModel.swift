import HailModel
import Observation

@MainActor
@Observable
final class RecentsModel {
    enum Phase: Equatable {
        case loading
        case loaded
        case failed
    }

    static let minimumFilledRows = 12

    private(set) var phase = Phase.loading
    private(set) var entries: [WireHistoryEntry] = []
    private(set) var nextCursor: String?
    private(set) var loadingMore = false
    private(set) var moreFailed = false
    private(set) var refreshFailed = false
    var commandFailed = false
    var filter = HistoryFilter.all

    @ObservationIgnored private let lookup: any LookupService
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private(set) var visible = false

    init(lookup: any LookupService, filter: HistoryFilter = .all) {
        self.lookup = lookup
        self.filter = filter
    }

    var hasMore: Bool { nextCursor != nil }

    func needsFilling(visibleRows: Int) -> Bool {
        phase == .loaded && hasMore && !loadingMore && !moreFailed
            && visibleRows < Self.minimumFilledRows
    }

    func reload() async {
        generation += 1
        let mine = generation
        moreFailed = false
        refreshFailed = false
        do {
            let page = try await lookup.historyPage(cursor: nil)
            guard mine == generation else {
                return
            }
            entries = page.entries
            nextCursor = page.nextCursor
            loadingMore = false
            phase = .loaded
            if visible {
                await markSeen()
            }
        } catch {
            guard mine == generation else {
                return
            }
            LookupLog.logger.error("history page failed: \(error.logCode, privacy: .public)")
            loadingMore = false
            if entries.isEmpty {
                phase = .failed
            } else {
                refreshFailed = true
            }
        }
    }

    func retry() async {
        phase = .loading
        await reload()
    }

    func loadMore() async {
        guard phase == .loaded, let cursor = nextCursor, !loadingMore else {
            return
        }
        loadingMore = true
        moreFailed = false
        let mine = generation
        do {
            let page = try await lookup.historyPage(cursor: cursor)
            guard mine == generation else {
                return
            }
            let known = Set(entries.map(\.id))
            entries += page.entries.filter { !known.contains($0.id) }
            nextCursor = page.nextCursor
        } catch {
            guard mine == generation else {
                return
            }
            LookupLog.logger.error("history more failed: \(error.logCode, privacy: .public)")
            moreFailed = true
        }
        loadingMore = false
    }

    func retryMore() async {
        moreFailed = false
        await loadMore()
    }

    func delete(ids: [String]) async {
        let removed = Set(ids)
        entries.removeAll { removed.contains($0.id) }
        var failed = false
        for id in ids {
            do {
                try await lookup.deleteHistoryEntry(id: id)
            } catch {
                if error == .code(.notFound) {
                    continue
                }
                LookupLog.logger.error("history delete failed: \(error.logCode, privacy: .public)")
                failed = true
            }
        }
        if failed {
            commandFailed = true
            await reload()
        }
    }

    func setVisible(_ value: Bool) async {
        let appeared = value && !visible
        visible = value
        if appeared {
            await markSeen()
        }
    }

    func markSeen() async {
        do {
            try await lookup.markHistorySeen()
        } catch {
            LookupLog.logger.error("history mark seen failed: \(error.logCode, privacy: .public)")
        }
    }
}
