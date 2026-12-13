#if DEBUG
    import Foundation
    import HailModel

    enum MockLaunchArguments {
        static func value(of flag: String) -> String? {
            let arguments = ProcessInfo.processInfo.arguments
            guard let index = arguments.firstIndex(of: flag), index + 1 < arguments.count else {
                return nil
            }
            return arguments[index + 1]
        }
    }

    extension MockScenario {
        var lookup: LookupMocks {
            switch self {
            case .recents: LookupMocks(history: LookupMocks.sampleHistory())
            case .recentsPaged: LookupMocks(history: LookupMocks.longHistory(count: 450))
            default: LookupMocks(history: [])
            }
        }
    }

    struct LookupMocks {
        static let pageSize = 200

        var history: [WireHistoryEntry]

        mutating func handle(_ request: Request) throws(CoreFailure) -> JSONValue {
            switch request {
            case .historyPage(let cursor, let search):
                return try encode(historyPage(cursor: cursor, search: search))
            case .historyDelete(let id):
                guard history.contains(where: { $0.id == id }) else {
                    throw CoreFailure.code(.notFound)
                }
                history.removeAll { $0.id == id }
                return .null
            case .historyClear:
                history = []
                return .null
            case .historyMarkSeen:
                return .null
            case .directorySearch(let text, let cursor, let limit):
                return try encode(directory(text: text, cursor: cursor, limit: limit))
            default:
                return .null
            }
        }

        private func encode(_ value: some Encodable) throws(CoreFailure) -> JSONValue {
            do {
                return try JSONValue(encoding: value)
            } catch {
                throw CoreFailure.invalidResponse
            }
        }

        private func historyPage(cursor: String?, search: String?) throws(CoreFailure)
            -> WireHistoryPage
        {
            var start = 0
            if let cursor {
                guard let offset = Int(cursor), offset >= 0 else {
                    throw CoreFailure.code(.invalidArgument)
                }
                start = offset
            }
            let end = min(start + Self.pageSize, history.count)
            let slice = start < end ? Array(history[start..<end]) : []
            return WireHistoryPage(entries: slice, nextCursor: end < history.count ? "\(end)" : nil)
        }

        private func directory(text: String, cursor: String?, limit: Int?) -> DirectoryReply {
            let needle = text.lowercased()
            if needle.contains("rate") {
                return DirectoryReply(status: "rate_limited", retryAfterSecs: 30)
            }
            if needle.contains("down") {
                return DirectoryReply(status: "unavailable", retryAfterSecs: nil)
            }
            if needle.contains("sup") {
                return DirectoryReply(status: "superseded")
            }
            let found = Self.people.filter { person in
                person.name.lowercased().contains(needle)
                    || person.extensions.contains { $0.contains(needle) }
                    || (person.email?.lowercased().contains(needle) ?? false)
                    || (person.department?.lowercased().contains(needle) ?? false)
            }
            let start = cursor.flatMap(Int.init) ?? 0
            let size = limit ?? 20
            let end = min(start + size, found.count)
            let slice = start < end ? Array(found[start..<end]) : []
            return DirectoryReply(
                status: "ok", entries: slice, nextCursor: end < found.count ? "\(end)" : nil)
        }

        struct DirectoryReply: Encodable {
            var status: String
            var retryAfterSecs: Int?
            var entries: [WireDirectoryEntry]?
            var nextCursor: String?

            func encode(to encoder: any Encoder) throws {
                var container = encoder.container(keyedBy: Keys.self)
                try container.encode(status, forKey: .status)
                try container.encodeIfPresent(retryAfterSecs, forKey: .retryAfterSecs)
                try container.encodeIfPresent(entries, forKey: .entries)
                if entries != nil {
                    try container.encode(nextCursor, forKey: .nextCursor)
                }
            }

            private enum Keys: String, CodingKey {
                case status
                case retryAfterSecs
                case entries
                case nextCursor
            }
        }

        static let people = [
            person("p-priya", "Priya Nair", "Sales", ["2002"], "priya.nair@example.com"),
            person("p-pricing", "Pricing desk", "Shared line", ["2090"], nil),
            person("p-marcus", "Marcus Chen", "Support", ["3012"], "marcus.chen@example.com"),
            person("p-helena", "Helena Weiss", "Finance", ["4410"], "helena.weiss@example.com"),
            person("p-hana", "Hana Kobayashi", "Sales", ["2014"], "hana.kobayashi@example.com"),
            person("p-daniel", "Daniel Okafor", "Warehouse", ["5120"], nil),
            person(
                "p-sofia", "Sofia Lindqvist", "Management", ["1001"], "sofia.lindqvist@example.com"),
        ]

        private static func person(
            _ id: String, _ name: String, _ department: String?, _ extensions: [String],
            _ email: String?
        ) -> WireDirectoryEntry {
            WireDirectoryEntry(
                id: id, name: name, extensions: extensions, email: email, department: department,
                source: "hail.example.com")
        }

        private static func entry(
            _ id: Int, _ kind: WireHistoryKind, _ peer: String, _ name: String?,
            _ account: String, daysAgo: Int, hour: Int, minute: Int, seconds: UInt64
        ) -> WireHistoryEntry {
            let calendar = Calendar.current
            let day = calendar.date(byAdding: .day, value: -daysAgo, to: Date()) ?? Date()
            let moment =
                calendar.date(bySettingHour: hour, minute: minute, second: 0, of: day) ?? day
            let connected = seconds > 0
            return WireHistoryEntry(
                id: "\(id)", kind: kind, peer: peer, displayName: name, accountId: account,
                startedAtMs: UInt64(moment.timeIntervalSince1970 * 1000),
                durationMs: seconds * 1000, connected: connected,
                reason: connected ? "normal" : "no_answer", sipStatus: nil)
        }

        static func sampleHistory() -> [WireHistoryEntry] {
            let line = "acc-sales-line"
            let queue = "acc-sales-queue"
            return [
                entry(
                    9, .answered, "3012", "Marcus Chen", line, daysAgo: 0, hour: 10, minute: 2,
                    seconds: 252),
                entry(
                    8, .missed, "+1 555 0142", nil, queue, daysAgo: 0, hour: 9, minute: 47,
                    seconds: 0),
                entry(
                    7, .outgoing, "2002", "Priya Nair", line, daysAgo: 0, hour: 9, minute: 30,
                    seconds: 760),
                entry(
                    6, .outgoing, "*97", "Voicemail", line, daysAgo: 0, hour: 9, minute: 5,
                    seconds: 48),
                entry(
                    5, .answered, "+44 20 7946 0958", "Omar Haddad", "acc-personal", daysAgo: 1,
                    hour: 17, minute: 20, seconds: 125),
                entry(
                    4, .outgoing, "+1 555 0177", nil, line, daysAgo: 1, hour: 16, minute: 2,
                    seconds: 0),
                entry(
                    3, .missed, "4410", "Helena Weiss", queue, daysAgo: 1, hour: 15, minute: 44,
                    seconds: 0),
                entry(
                    2, .missed, "4410", "Helena Weiss", queue, daysAgo: 1, hour: 15, minute: 40,
                    seconds: 0),
                entry(
                    1, .rejected, "5120", "Daniel Okafor", line, daysAgo: 3, hour: 11, minute: 15,
                    seconds: 0),
            ]
        }

        static func longHistory(count: Int) -> [WireHistoryEntry] {
            let accounts = ["acc-sales-line", "acc-sales-queue", "acc-personal", "acc-gone"]
            let kinds: [WireHistoryKind] = [.answered, .missed, .outgoing, .outgoing, .rejected]
            let names = [people[0], people[2], people[3], people[4], people[5]]
            return (0..<count).map { index in
                let who = names[index % names.count]
                let named = index % 3 != 0
                let kind = kinds[index % kinds.count]
                return entry(
                    count - index, kind, who.extensions[0], named ? who.name : nil,
                    accounts[index % accounts.count], daysAgo: index / 6,
                    hour: 18 - (index % 6) * 2, minute: (index * 7) % 60,
                    seconds: kind == .missed || kind == .rejected ? 0 : UInt64(30 + index))
            }
        }
    }
#endif
