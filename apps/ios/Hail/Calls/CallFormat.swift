import Foundation
import HailModel

enum CallClock {
    static func seconds(from startMs: UInt64, to nowMs: UInt64) -> Int {
        guard nowMs > startMs else {
            return 0
        }
        return Int(clamping: (nowMs - startMs) / 1000)
    }

    static func timer(_ seconds: Int) -> String {
        let clamped = max(0, seconds)
        let hours = clamped / 3600
        let minutes = (clamped % 3600) / 60
        let rest = clamped % 60
        if hours > 0 {
            return "\(hours):" + twoDigits(minutes) + ":" + twoDigits(rest)
        }
        return twoDigits(minutes) + ":" + twoDigits(rest)
    }

    static func duration(_ seconds: Int) -> String {
        let clamped = max(0, seconds)
        let hours = clamped / 3600
        let minutes = (clamped % 3600) / 60
        let rest = clamped % 60
        if hours > 0 {
            return "\(hours):" + twoDigits(minutes) + ":" + twoDigits(rest)
        }
        return "\(minutes):" + twoDigits(rest)
    }

    private static func twoDigits(_ value: Int) -> String {
        value < 10 ? "0\(value)" : "\(value)"
    }
}

struct CallParty: Equatable {
    static let extensionDigits = 6

    let name: String?
    let number: String

    init(name: String?, peer: String) {
        let trimmed = name?.trimmingCharacters(in: .whitespaces)
        self.name = trimmed?.isEmpty == false ? trimmed : nil
        self.number = Self.displayNumber(peer)
    }

    var title: String { name ?? number }

    var isExtension: Bool {
        !number.isEmpty && number.count <= Self.extensionDigits
            && number.allSatisfy { $0.isASCII && $0.isNumber }
    }

    var initials: String {
        guard let name else {
            return "#"
        }
        let words = name.split(whereSeparator: { $0.isWhitespace })
        guard let first = words.first?.first else {
            return "#"
        }
        guard words.count > 1, let last = words.last?.first else {
            return String(first).uppercased()
        }
        return (String(first) + String(last)).uppercased()
    }

    static func displayNumber(_ peer: String) -> String {
        var address = peer
        for scheme in ["sips:", "sip:"] where address.lowercased().hasPrefix(scheme) {
            address.removeFirst(scheme.count)
            break
        }
        guard address.count != peer.count, let at = address.lastIndex(of: "@") else {
            return unescaped(address)
        }
        let user = String(address[address.startIndex..<at])
        return unescaped(user.isEmpty ? address : user)
    }

    private static func unescaped(_ text: String) -> String {
        text.replacingOccurrences(of: "%23", with: "#")
    }
}

struct CallFailureText: Equatable {
    let key: String
    let status: Int?

    init(_ failure: WireCallFailure) {
        if let status = failure.status {
            if let key = Self.statusKeys[status] {
                self.key = key
                self.status = nil
                return
            }
            if (500...599).contains(status) {
                self.key = "ios.calls.failure.server"
                self.status = nil
                return
            }
            if (400...499).contains(status) || (600...699).contains(status) {
                self.key = "ios.calls.failure.refused"
                self.status = status
                return
            }
        }
        self.key = Self.reasonKey(failure.reason)
        self.status = nil
    }

    private static let statusKeys: [Int: String] = [
        404: "ios.calls.failure.not_found",
        484: "ios.calls.failure.incomplete",
        401: "ios.calls.failure.forbidden",
        403: "ios.calls.failure.forbidden",
        407: "ios.calls.failure.forbidden",
        480: "ios.calls.failure.unavailable",
        408: "ios.calls.failure.unavailable",
        486: "ios.calls.failure.busy",
        600: "ios.calls.failure.busy",
        488: "ios.calls.failure.media",
        606: "ios.calls.failure.media",
    ]

    private static func reasonKey(_ reason: WireCallFailureReason) -> String {
        switch reason {
        case .busy: "ios.calls.failure.busy"
        case .noAnswer: "ios.calls.failure.no_answer"
        case .network: "ios.calls.failure.network"
        case .rejected, .failed: "ios.calls.failure.failed"
        case .other, .unknown: "ios.calls.failure.other"
        }
    }
}

enum CallQuality: Equatable {
    case good
    case fair
    case poor

    static let goodScore = 4.0
    static let fairScore = 3.6

    init?(score: Double?) {
        guard let score else {
            return nil
        }
        if score >= Self.goodScore {
            self = .good
        } else if score >= Self.fairScore {
            self = .fair
        } else {
            self = .poor
        }
    }
}

enum CallEncryption: Equatable {
    case encrypted
    case notEncrypted
    case unknown

    init(stats: WireCallStats?, account: WireAccount?) {
        switch stats?.mediaEncryption {
        case .unencrypted:
            self = .notEncrypted
        case .sdesSrtp, .dtlsSrtp:
            self = .encrypted
        default:
            self = account?.manual?.srtp == .required ? .encrypted : .unknown
        }
    }
}
