import Foundation
import HailModel
import Testing

@MainActor
final class HistoryGate {
    private var continuation: CheckedContinuation<Void, Never>?

    func wait() async {
        await withCheckedContinuation { continuation = $0 }
    }

    func waiting() async {
        while continuation == nil {
            await Task.yield()
        }
    }

    func open() {
        continuation?.resume()
        continuation = nil
    }
}

@MainActor
final class FakeLookup: LookupService {
    var pages: [String: WireHistoryPage] = [:]
    var deleteFailure: CoreFailure?
    var historyFailure: CoreFailure?
    private(set) var seenCount = 0
    var beforeHistory: () async -> Void = {}
    var search: (String, String?) async throws(CoreFailure) -> WireDirectoryResult = { _, _ in
        .superseded
    }

    func historyPage(cursor: String?) async throws(CoreFailure) -> WireHistoryPage {
        await beforeHistory()
        if let historyFailure {
            throw historyFailure
        }
        return pages[cursor ?? ""] ?? WireHistoryPage(entries: [], nextCursor: nil)
    }

    func deleteHistoryEntry(id: String) async throws(CoreFailure) {
        if let deleteFailure {
            throw deleteFailure
        }
    }

    func markHistorySeen() async throws(CoreFailure) {
        seenCount += 1
    }

    func searchDirectory(text: String, cursor: String?) async throws(CoreFailure)
        -> WireDirectoryResult
    {
        try await search(text, cursor)
    }
}

private let utc: Calendar = {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = TimeZone(secondsFromGMT: 0) ?? .gmt
    return calendar
}()

private let now = Date(timeIntervalSince1970: 1_797_163_200)

private let format = HistoryFormat(calendar: utc, locale: Locale(identifier: "en_GB"), now: now)

private func entry(
    _ id: String, _ kind: WireHistoryKind = .answered, peer: String = "3012",
    name: String? = "Marcus Chen", account: String = "line", hoursAgo: Double = 1,
    connected: Bool = true, durationMs: UInt64 = 252_000
) -> WireHistoryEntry {
    WireHistoryEntry(
        id: id, kind: kind, peer: peer, displayName: name, accountId: account,
        startedAtMs: UInt64((now.timeIntervalSince1970 - hoursAgo * 3600) * 1000),
        durationMs: durationMs, connected: connected, reason: "normal", sipStatus: nil)
}

private func account(_ id: String, _ status: WireAccountStatus) -> WireAccount {
    WireAccount(
        id: id, kind: .provisioned, label: id, address: "\(id)@pbx.example.com", authUser: nil,
        locked: true, status: status, manual: nil)
}

private func person(_ id: String, _ name: String) -> WireDirectoryEntry {
    WireDirectoryEntry(
        id: id, name: name, extensions: ["1"], email: nil, department: nil, source: "x")
}

struct PeerAndNameTests {
    @Test func sipUriShowsTheUserPart() {
        let peer = PeerLabel(peer: "<sip:3012@pbx.example.com;transport=tls>")
        #expect(peer.number == "3012")
        #expect(peer.isExtension)
        #expect(peer.dialTarget == "3012")
    }

    @Test func longNumberIsNotAnExtension() {
        #expect(!PeerLabel(peer: "sip:+442079460958@carrier.example").isExtension)
    }

    @Test func nameLikeUserKeepsTheWholeUriToDial() {
        let peer = PeerLabel(peer: "sip:alice@host.example")
        #expect(peer.number == "alice@host.example")
        #expect(peer.dialTarget == "sip:alice@host.example")
    }

    @Test func anEscapedHashReachesTheKeypadAndAFullUriDoesNot() {
        let peer = PeerLabel(peer: "sip:*72%23@pbx.example.com:5062")
        #expect(peer.number == "*72#")
        #expect(peer.dialTarget == "*72#")
        #expect(DialTarget.accepts(peer.dialTarget))
        let named = PeerLabel(peer: "sip:alexander.petrov@pbx.example.com")
        #expect(!DialTarget.accepts(named.dialTarget))
    }

    @Test func uriWithParametersOrNameIsReducedToAPlainUriToDial() {
        #expect(
            PeerLabel(peer: "sip:alice@host.example;transport=tls").dialTarget
                == "sip:alice@host.example")
        #expect(
            PeerLabel(peer: "Alice <sips:alice@host.example;user=phone>").dialTarget
                == "sips:alice@host.example")
    }

    @Test func initialsUseFirstAndLastWord() {
        #expect(PersonInitials.of("Priya Nair") == "PN")
        #expect(PersonInitials.of("Pricing desk") == "PD")
        #expect(PersonInitials.of("Madonna") == "M")
        #expect(PersonInitials.of("+1 555 0142") == "")
    }
}

struct HistoryRowTests {
    @Test func kindMapsDirectionAndOutcome() {
        #expect(HistoryRowKind(entry: entry("1", .outgoing, connected: true)) == .outgoing)
        #expect(HistoryRowKind(entry: entry("1", .outgoing, connected: false)) == .noAnswer)
        #expect(HistoryRowKind(entry: entry("1", .rejected)) == .declined)
        #expect(!HistoryRowKind.noAnswer.isIncoming)
        #expect(HistoryRowKind.missed.isIncoming)
    }

    @Test func consecutiveCallsOfOnePeerFormOneRow() {
        let entries = [
            entry("3", .missed, hoursAgo: 1), entry("2", .missed, hoursAgo: 2),
            entry("1", .missed, account: "queue", hoursAgo: 3),
        ]
        let rows = HistoryRows.rows(entries, format: format)
        #expect(rows.count == 2)
        #expect(rows[0].ids == ["3", "2"])
        #expect(rows[0].title == "Marcus Chen (2)")
    }

    @Test func nameEqualToNumberIsDropped() {
        let rows = HistoryRows.rows([entry("1", peer: "3012", name: "3012")], format: format)
        #expect(rows[0].displayName == nil)
        #expect(rows[0].numberLine == nil)
    }

    @Test func daysAreHeadedAndMissedFilterKeepsOnlyMissed() {
        let entries = [
            entry("3", .answered, hoursAgo: 1), entry("2", .missed, hoursAgo: 2),
            entry("1", .missed, hoursAgo: 30),
        ]
        let all = HistoryRows.sections(entries: entries, filter: .all, format: format)
        #expect(all.map(\.heading) == [.today, .yesterday])
        let missed = HistoryRows.sections(entries: entries, filter: .missed, format: format)
        #expect(missed.flatMap(\.rows).map(\.id) == ["2", "1"])
    }

    @Test func timeAndDurationAreFormatted() {
        let row = HistoryRows.rows([entry("1", hoursAgo: 2)], format: format)[0]
        #expect(row.time == "10:00")
        #expect(row.duration == "4:12")
        #expect(format.duration(milliseconds: 3_725_000) == "1:02:05")
        let unanswered = entry("2", .outgoing, connected: false, durationMs: 0)
        #expect(HistoryRows.rows([unanswered], format: format)[0].duration == nil)
    }

    @Test func olderDaysUseTheWeekdayThenTheDate() {
        let week = format.heading(for: utc.startOfDay(for: now.addingTimeInterval(-3 * 86400)))
        #expect(week == .date("Thursday"))
        let older = format.heading(for: utc.startOfDay(for: now.addingTimeInterval(-20 * 86400)))
        #expect(older == .date("23 Nov 2026"))
    }
}

struct CallBackTests {
    @Test func callBackNeedsTheRegisteredAccountOfTheEntry() {
        let accounts = [account("line", .registered), account("queue", .failed)]
        #expect(CallBack.resolve(accountId: "line", accounts: accounts).canCall)
        #expect(!CallBack.resolve(accountId: "queue", accounts: accounts).canCall)
        #expect(CallBack.resolve(accountId: "gone", accounts: accounts) == .removed)
    }

    @Test func defaultAccountPrefersChosenThenRegistered() {
        let accounts = [
            account("a", .failed), account("b", .registered), account("c", .offByPolicy),
        ]
        #expect(DialAccounts.pick(accounts: accounts)?.id == "b")
        #expect(DialAccounts.pick(accounts: accounts, chosenId: "a")?.id == "a")
        #expect(DialAccounts.pick(accounts: accounts, chosenId: "c")?.id == "b")
    }

    @Test func missingAccountOfTheEntryIsNeverReplacedSilently() {
        let accounts = [account("a", .registered), account("c", .offByPolicy)]
        #expect(DialAccounts.pick(accounts: accounts, preferredId: "a")?.id == "a")
        #expect(DialAccounts.pick(accounts: accounts, preferredId: "gone") == nil)
        #expect(DialAccounts.pick(accounts: accounts, preferredId: "c") == nil)
        #expect(
            DialAccounts.pick(accounts: accounts, chosenId: "a", preferredId: "gone")?.id == "a")
    }

    @Test func rememberedAccountIsUsedOnlyWhenOffered() {
        let accounts = [
            account("a", .failed), account("b", .registered), account("c", .offByPolicy),
        ]
        #expect(DialAccounts.pick(accounts: accounts, rememberedId: "a")?.id == "a")
        #expect(DialAccounts.pick(accounts: accounts, rememberedId: "gone")?.id == "b")
        #expect(DialAccounts.pick(accounts: accounts, rememberedId: "c")?.id == "b")
        #expect(DialAccounts.pick(accounts: accounts, rememberedId: nil)?.id == "b")
    }

    @Test func rememberedAccountComesAfterChosenAndPreferred() {
        let accounts = [
            account("a", .failed), account("b", .registered), account("d", .registered),
        ]
        #expect(DialAccounts.pick(accounts: accounts, chosenId: "d", rememberedId: "a")?.id == "d")
        #expect(
            DialAccounts.pick(accounts: accounts, preferredId: "b", rememberedId: "a")?.id == "b")
        #expect(
            DialAccounts.pick(accounts: accounts, preferredId: "gone", rememberedId: "a") == nil)
        #expect(
            DialAccounts.pick(
                accounts: accounts, chosenId: "d", preferredId: "b", rememberedId: "a")?.id == "d")
    }
}

struct DirectoryQueryTests {
    @Test func textIsTrimmedStrippedAndCut() {
        #expect(DirectoryQuery.normalised(" pri\u{7}ya ") == "priya")
        #expect(DirectoryQuery.normalised("p") == nil)
        #expect(DirectoryQuery.normalised(String(repeating: "a", count: 90))?.count == 64)
    }

    @Test func matchIsFoundIgnoringCase() {
        let split = MatchSplit(name: "Priya Nair", query: "pri")
        #expect(split == MatchSplit(name: "Priya Nair", query: "Pri"))
        #expect(split.before == "" && split.match == "Pri" && split.after == "ya Nair")
    }
}

@MainActor
struct DirectoryModelTests {
    @Test func olderResultNeverReplacesTheNewerSearch() async {
        let lookup = FakeLookup()
        var gate: CheckedContinuation<Void, Never>?
        let older = WireDirectoryResult.page(
            WireDirectoryPage(entries: [person("old", "Old")], nextCursor: nil))
        let newer = WireDirectoryResult.page(
            WireDirectoryPage(entries: [person("new", "New")], nextCursor: nil))
        lookup.search = { text, _ in
            if text == "pr" {
                await withCheckedContinuation { gate = $0 }
                return older
            }
            return newer
        }
        let model = DirectoryModel(lookup: lookup)
        let first = Task { await model.search("pr") }
        await Task.yield()
        await model.search("pri")
        gate?.resume()
        await first.value
        #expect(model.entries.map(\.id) == ["new"])
        #expect(model.query == "pri")
    }

    @Test func statusesMapToTheirOwnPhases() async {
        let lookup = FakeLookup()
        let model = DirectoryModel(lookup: lookup)
        lookup.search = { _, _ in .rateLimited(retryAfterSecs: 30) }
        await model.search("zz")
        #expect(model.phase == .rateLimited)
        #expect(model.retryCountdown == 30)
        lookup.search = { _, _ in .superseded }
        await model.search("zz")
        #expect(model.phase == .interrupted)
        #expect(model.retryCountdown == 0)
        lookup.search = { _, _ in .page(WireDirectoryPage(entries: [], nextCursor: nil)) }
        await model.search("zz")
        #expect(model.phase == .noResults)
        #expect(DirectoryModel.clamped(nil) == 10)
        #expect(DirectoryModel.clamped(9000) == 300)
    }
}

@MainActor
struct RecentsModelTests {
    @Test func nextPageIsAppendedWithoutRepeats() async {
        let lookup = FakeLookup()
        lookup.pages[""] = WireHistoryPage(entries: [entry("2"), entry("1")], nextCursor: "c")
        lookup.pages["c"] = WireHistoryPage(entries: [entry("1"), entry("0")], nextCursor: nil)
        let model = RecentsModel(lookup: lookup)
        await model.reload()
        await model.loadMore()
        #expect(model.entries.map(\.id) == ["2", "1", "0"])
        #expect(!model.hasMore)
    }

    @Test func failedRefreshKeepsTheLoadedList() async {
        let lookup = FakeLookup()
        lookup.pages[""] = WireHistoryPage(entries: [entry("1")], nextCursor: nil)
        let model = RecentsModel(lookup: lookup)
        await model.reload()
        lookup.historyFailure = .code(.failed)
        await model.reload()
        #expect(model.phase == .loaded)
        #expect(model.refreshFailed)
        #expect(model.entries.map(\.id) == ["1"])
        lookup.historyFailure = nil
        await model.reload()
        #expect(!model.refreshFailed)
    }

    @Test func failedFirstLoadShowsTheFailure() async {
        let lookup = FakeLookup()
        lookup.historyFailure = .code(.failed)
        let model = RecentsModel(lookup: lookup)
        await model.reload()
        #expect(model.phase == .failed)
    }

    @Test func reloadAfterAFailureKeepsTheFailureUntilTheAnswer() async {
        let lookup = FakeLookup()
        lookup.historyFailure = .code(.failed)
        let model = RecentsModel(lookup: lookup)
        await model.reload()
        #expect(model.phase == .failed)
        lookup.historyFailure = nil
        lookup.pages[""] = WireHistoryPage(entries: [entry("1")], nextCursor: nil)
        let gate = HistoryGate()
        lookup.beforeHistory = { await gate.wait() }
        let pending = Task { await model.reload() }
        await gate.waiting()
        #expect(model.phase == .failed)
        gate.open()
        await pending.value
        #expect(model.phase == .loaded)
    }

    @Test func reloadWithLoadedEntriesDoesNotTouchThePhase() async {
        let lookup = FakeLookup()
        lookup.pages[""] = WireHistoryPage(entries: [entry("1")], nextCursor: nil)
        let model = RecentsModel(lookup: lookup)
        await model.reload()
        let gate = HistoryGate()
        lookup.beforeHistory = { await gate.wait() }
        let pending = Task { await model.reload() }
        await gate.waiting()
        #expect(model.phase == .loaded)
        gate.open()
        await pending.value
        #expect(model.phase == .loaded)
    }

    @Test func deleteIgnoresAGoneEntryButReportsOtherFailures() async {
        let lookup = FakeLookup()
        lookup.pages[""] = WireHistoryPage(entries: [entry("2"), entry("1")], nextCursor: nil)
        let model = RecentsModel(lookup: lookup)
        await model.reload()
        lookup.deleteFailure = .code(.notFound)
        await model.delete(ids: ["2"])
        #expect(!model.commandFailed)
        lookup.deleteFailure = .code(.failed)
        await model.delete(ids: ["1"])
        #expect(model.commandFailed)
        #expect(model.entries.count == 2)
    }

    @Test func retryShowsTheLoadingStateUntilTheAnswer() async {
        let lookup = FakeLookup()
        lookup.historyFailure = .code(.failed)
        let model = RecentsModel(lookup: lookup)
        await model.reload()
        #expect(model.phase == .failed)
        lookup.historyFailure = nil
        lookup.pages[""] = WireHistoryPage(entries: [entry("1")], nextCursor: nil)
        let gate = HistoryGate()
        lookup.beforeHistory = { await gate.wait() }
        let pending = Task { await model.retry() }
        await gate.waiting()
        #expect(model.phase == .loading)
        gate.open()
        await pending.value
        #expect(model.phase == .loaded)
    }

    @Test func aReloadFinishingWhileHiddenDoesNotMarkSeen() async {
        let lookup = FakeLookup()
        lookup.pages[""] = WireHistoryPage(entries: [entry("1")], nextCursor: nil)
        let model = RecentsModel(lookup: lookup)
        await model.reload()
        #expect(lookup.seenCount == 0)
    }

    @Test func aReloadFinishingWhileVisibleMarksSeen() async {
        let lookup = FakeLookup()
        lookup.pages[""] = WireHistoryPage(entries: [entry("1")], nextCursor: nil)
        let model = RecentsModel(lookup: lookup)
        await model.setVisible(true)
        #expect(lookup.seenCount == 1)
        await model.reload()
        #expect(lookup.seenCount == 2)
    }

    @Test func becomingVisibleMarksSeenOnceAndHidingDoesNot() async {
        let lookup = FakeLookup()
        let model = RecentsModel(lookup: lookup)
        await model.setVisible(true)
        await model.setVisible(true)
        #expect(lookup.seenCount == 1)
        await model.setVisible(false)
        #expect(lookup.seenCount == 1)
        await model.setVisible(true)
        #expect(lookup.seenCount == 2)
    }

    @Test func visibilityIsReadWhenTheReloadFinishes() async {
        let lookup = FakeLookup()
        lookup.pages[""] = WireHistoryPage(entries: [entry("1")], nextCursor: nil)
        let model = RecentsModel(lookup: lookup)
        await model.setVisible(true)
        let gate = HistoryGate()
        lookup.beforeHistory = { await gate.wait() }
        let pending = Task { await model.reload() }
        await gate.waiting()
        await model.setVisible(false)
        gate.open()
        await pending.value
        #expect(lookup.seenCount == 1)
    }
}
