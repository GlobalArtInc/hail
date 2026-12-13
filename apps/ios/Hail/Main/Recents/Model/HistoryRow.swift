import Foundation
import HailModel

enum HistoryFilter: CaseIterable, Equatable {
    case all
    case missed
}

enum HistoryRowKind: Equatable {
    case incoming
    case missed
    case declined
    case outgoing
    case noAnswer
    case other

    init(entry: WireHistoryEntry) {
        switch entry.kind {
        case .answered: self = .incoming
        case .missed: self = .missed
        case .rejected: self = .declined
        case .outgoing: self = entry.connected ? .outgoing : .noAnswer
        case .unknown: self = .other
        }
    }

    var isIncoming: Bool {
        switch self {
        case .outgoing, .noAnswer: false
        case .incoming, .missed, .declined, .other: true
        }
    }
}

enum HistoryHeading: Equatable {
    case today
    case yesterday
    case date(String)
}

struct HistoryRow: Identifiable, Equatable {
    let id: String
    var ids: [String]
    let peer: PeerLabel
    let displayName: String?
    let kind: HistoryRowKind
    let accountId: String
    var count: Int
    let startedAt: Date
    let time: String
    let duration: String?

    var title: String {
        let name = displayName ?? peer.number
        return count > 1 ? "\(name) (\(count))" : name
    }

    var numberLine: PeerLabel? {
        displayName == nil ? nil : peer
    }

    var contact: ContactPerson {
        ContactPerson(peer: peer, displayName: displayName, accountId: accountId)
    }
}

struct HistorySection: Identifiable, Equatable {
    let id: Date
    let heading: HistoryHeading
    let rows: [HistoryRow]
}

struct HistoryFormat {
    var calendar: Calendar
    var locale: Locale
    var now: Date

    static let weekdayWindowDays = 6

    func date(milliseconds: UInt64) -> Date {
        Date(timeIntervalSince1970: Double(milliseconds) / 1000)
    }

    func time(_ date: Date) -> String {
        date.formatted(
            Date.FormatStyle(
                date: .omitted, time: .shortened, locale: locale, calendar: calendar,
                timeZone: calendar.timeZone))
    }

    func duration(milliseconds: UInt64) -> String {
        let total = milliseconds / 1000
        let hours = total / 3600
        let minutes = (total % 3600) / 60
        let seconds = total % 60
        let tail = String(format: "%02d", Int(seconds))
        if hours > 0 {
            return "\(hours):\(String(format: "%02d", Int(minutes))):\(tail)"
        }
        return "\(minutes):\(tail)"
    }

    func heading(for day: Date) -> HistoryHeading {
        if calendar.isDate(day, inSameDayAs: now) {
            return .today
        }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now),
            calendar.isDate(day, inSameDayAs: yesterday)
        {
            return .yesterday
        }
        let startNow = calendar.startOfDay(for: now)
        let age = calendar.dateComponents([.day], from: day, to: startNow).day ?? Int.max
        let style: Date.FormatStyle
        if age >= 0 && age <= Self.weekdayWindowDays {
            style = Date.FormatStyle(
                locale: locale, calendar: calendar, timeZone: calendar.timeZone
            ).weekday(.wide)
        } else {
            style = Date.FormatStyle(
                locale: locale, calendar: calendar, timeZone: calendar.timeZone
            ).day().month(.abbreviated).year()
        }
        return .date(day.formatted(style))
    }
}

enum HistoryRows {
    static func sections(
        entries: [WireHistoryEntry], filter: HistoryFilter, format: HistoryFormat
    ) -> [HistorySection] {
        let visible = entries.filter { filter == .all || $0.kind == .missed }
        var order: [Date] = []
        var buckets: [Date: [WireHistoryEntry]] = [:]
        for entry in visible {
            let day = format.calendar.startOfDay(
                for: format.date(milliseconds: entry.startedAtMs))
            if buckets[day] == nil {
                order.append(day)
            }
            buckets[day, default: []].append(entry)
        }
        return order.map { day in
            HistorySection(
                id: day, heading: format.heading(for: day),
                rows: rows(buckets[day] ?? [], format: format))
        }
    }

    static func rows(_ entries: [WireHistoryEntry], format: HistoryFormat) -> [HistoryRow] {
        var rows: [HistoryRow] = []
        for entry in entries {
            let peer = PeerLabel(peer: entry.peer)
            let kind = HistoryRowKind(entry: entry)
            if let last = rows.last, last.peer.number == peer.number, last.kind == kind,
                last.accountId == entry.accountId
            {
                rows[rows.count - 1].ids.append(entry.id)
                rows[rows.count - 1].count += 1
                continue
            }
            let started = format.date(milliseconds: entry.startedAtMs)
            rows.append(
                HistoryRow(
                    id: entry.id, ids: [entry.id], peer: peer,
                    displayName: displayName(entry.displayName, peer: peer), kind: kind,
                    accountId: entry.accountId, count: 1, startedAt: started,
                    time: format.time(started),
                    duration: entry.connected
                        ? format.duration(milliseconds: entry.durationMs) : nil))
        }
        return rows
    }

    private static func displayName(_ name: String?, peer: PeerLabel) -> String? {
        guard let trimmed = name?.trimmingCharacters(in: .whitespacesAndNewlines),
            !trimmed.isEmpty, trimmed != peer.number
        else {
            return nil
        }
        return trimmed
    }
}
