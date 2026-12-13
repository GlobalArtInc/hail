#if DEBUG
    import Foundation
    import HailModel
    import Observation

    enum CallMocks {
        static let salesLine = "acc-sales-line"
        static let personal = "acc-personal"

        static let directory: [WireDirectoryEntry] = [
            entry("dir-priya", "Priya Nair", "2002", "Sales"),
            entry("dir-pricing", "Pricing desk", "2090", "Shared line"),
            entry("dir-marcus", "Marcus Chen", "3012", "Support"),
            entry("dir-helena", "Helena Weiss", "4410", "Finance"),
            entry("dir-hana", "Hana Kobayashi", "2014", "Sales"),
        ]

        private static func entry(
            _ id: String, _ name: String, _ number: String, _ department: String
        ) -> WireDirectoryEntry {
            WireDirectoryEntry(
                id: id, name: name, extensions: [number], email: nil, department: department,
                source: "directory")
        }

        static func nowMs() -> UInt64 {
            UInt64(max(0, Date().timeIntervalSince1970 * 1000))
        }

        static func call(
            _ id: String, line: Int = 1, account: String = salesLine,
            direction: WireCallDirection = .outgoing, peer: String = "3012",
            name: String? = "Marcus Chen", phase: WireCallPhase = .established,
            media: WireCallMedia = .live, answeredSecondsAgo: Int? = 252, muted: Bool = false,
            transfer: WireTransfer = WireTransfer(kind: .noTransfer, stage: nil, consultId: nil),
            consultFor: String? = nil
        ) -> WireCall {
            let now = nowMs()
            let answered = answeredSecondsAgo.map { now - UInt64($0) * 1000 }
            return WireCall(
                id: id, line: line, accountId: account, direction: direction, peer: peer,
                displayName: name, phase: phase, media: media, remoteHold: false, muted: muted,
                ending: false, startedAtMs: answered ?? now, answeredAtMs: answered,
                transfer: transfer, consultFor: consultFor, transferRequest: nil)
        }

        static func stats(
            encryption: WireMediaEncryption = .sdesSrtp, partial: Bool = false
        ) -> WireCallStats {
            WireCallStats(
                codec: "Opus", packetsSent: 5200, packetsReceived: 5180, packetsLost: 21,
                lossPercent: 0.4, jitterMs: 12, roundTripMs: partial ? nil : 38,
                estimatedMos: partial ? nil : 4.3, mediaPath: partial ? nil : .relayed,
                signalling: partial ? nil : .tls, mediaEncryption: encryption)
        }

        static func state(for scenario: MockScenario) -> WireState {
            var state = MockState.signedIn(devMode: false)
            switch scenario {
            case .callOutgoing:
                state.calls = [
                    call("call-1", phase: .ringing, answeredSecondsAgo: nil)
                ]
            case .callActive:
                state.calls = [call("call-1")]
                state.diagnostics.stats = ["call-1": stats()]
            case .callControls:
                state.calls = [call("call-1", answeredSecondsAgo: 455, muted: true)]
                state.diagnostics.stats = ["call-1": stats()]
            case .callHold:
                state.calls = [call("call-1", media: .held)]
                state.diagnostics.stats = ["call-1": stats()]
            case .callTwo:
                state.calls = [
                    call("call-1", media: .held),
                    call(
                        "call-2", line: 2, peer: "2002", name: "Priya Nair", answeredSecondsAgo: 18),
                ]
                state.diagnostics.stats = ["call-1": stats(), "call-2": stats()]
            case .callIncoming:
                state.calls = [
                    call(
                        "call-1", direction: .incoming, peer: "2002", name: "Priya Nair",
                        phase: .incoming, answeredSecondsAgo: nil)
                ]
            case .callWaiting:
                state.calls = [
                    call("call-1"),
                    call(
                        "call-2", line: 2, direction: .incoming, peer: "2002", name: "Priya Nair",
                        phase: .incoming, answeredSecondsAgo: nil),
                ]
                state.diagnostics.stats = ["call-1": stats()]
            case .callUnencrypted:
                state.calls = [
                    call(
                        "call-1", account: personal, peer: "+44 20 7946 0958", name: "Omar Haddad",
                        answeredSecondsAgo: 80)
                ]
                state.diagnostics.stats = ["call-1": stats(encryption: .unencrypted)]
            case .callDiagnostics:
                state.calls = [call("call-1")]
                state.diagnostics.stats = ["call-1": stats(partial: true)]
            case .callConsult:
                state.calls = [
                    call(
                        "call-1", media: .held,
                        transfer: WireTransfer(
                            kind: .consulting, stage: nil, consultId: "call-2")),
                    call(
                        "call-2", line: 2, peer: "2002", name: "Priya Nair", answeredSecondsAgo: 35,
                        consultFor: "call-1"),
                ]
                state.diagnostics.stats = ["call-1": stats(), "call-2": stats()]
            case .callBlind:
                state.calls = [
                    call(
                        "call-1",
                        transfer: WireTransfer(kind: .blind, stage: .ringing, consultId: nil))
                ]
                state.diagnostics.stats = ["call-1": stats()]
            case .callEnded:
                state.calls = [call("call-1")]
                state.diagnostics.stats = ["call-1": stats()]
            case .callFailed:
                state.calls = [
                    call(
                        "call-1", peer: "+1 555 0177", name: nil, phase: .ringing,
                        answeredSecondsAgo: nil)
                ]
            default:
                break
            }
            return state
        }

        @MainActor
        static func routes(for scenario: MockScenario) -> (any AudioRouteControlling)? {
            guard scenario.isCall else {
                return nil
            }
            let basic = [
                AudioRoute(id: "receiver", kind: .receiver, name: "iPhone"),
                AudioRoute(id: "speaker", kind: .speaker, name: "Speaker"),
            ]
            if scenario == .callControls {
                return CallMockRoutes(
                    AudioRouteSnapshot(
                        routes: basic + [
                            AudioRoute(id: "headset", kind: .bluetooth, name: "Ana's headset"),
                            AudioRoute(id: "wired", kind: .wired, name: "Wired headphones"),
                        ], currentId: "headset"))
            }
            return CallMockRoutes(AudioRouteSnapshot(routes: basic, currentId: "receiver"))
        }

        static func launchOptions(arguments: [String]) -> CallLaunchOptions {
            var options = CallLaunchOptions.standard
            if let name = value(of: "-HailMockCallPanel", in: arguments) {
                switch name {
                case "keypad": options.panel = .keypad
                case "add": options.panel = .add
                case "diagnostics": options.panel = .diagnostics
                case "more": options.panel = .more
                case "audio": options.panel = .audio
                case "transfer": options.panel = .transfer
                case "minimised": options.minimised = true
                default: preconditionFailure("unknown call panel \(name)")
                }
            }
            if let seconds = value(of: "-HailMockEndedSeconds", in: arguments).flatMap(Double.init)
            {
                options.endedSeconds = seconds
            }
            options.transferTarget = value(of: "-HailMockTransferTarget", in: arguments)
            options.sentDigits = value(of: "-HailMockSentDigits", in: arguments)
            options.dialText = value(of: "-HailMockDialText", in: arguments)
            options.autoPick = value(of: "-HailMockAutoPick", in: arguments) == "1"
            return options
        }

        private static func value(of flag: String, in arguments: [String]) -> String? {
            guard let index = arguments.firstIndex(of: flag), index + 1 < arguments.count else {
                return nil
            }
            return arguments[index + 1]
        }
    }

    @MainActor
    @Observable
    final class CallMockRoutes: AudioRouteControlling {
        private(set) var snapshot: AudioRouteSnapshot

        init(_ snapshot: AudioRouteSnapshot) {
            self.snapshot = snapshot
        }

        func setSpeaker(_ on: Bool) async throws(CoreFailure) {
            snapshot.currentId = on ? "speaker" : "receiver"
        }

        func select(routeId: String) async throws(CoreFailure) {
            guard snapshot.routes.contains(where: { $0.id == routeId }) else {
                throw CoreFailure.code(.invalidArgument)
            }
            snapshot.currentId = routeId
        }
    }

    extension MockScenario {
        var isCall: Bool {
            switch self {
            case .callOutgoing, .callActive, .callControls, .callHold, .callTwo, .callIncoming,
                .callWaiting, .callUnencrypted, .callDiagnostics, .callConsult, .callBlind,
                .callEnded, .callFailed:
                true
            default:
                false
            }
        }
    }
#endif
