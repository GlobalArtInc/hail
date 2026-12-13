#if DEBUG
    import Foundation
    import HailModel

    extension MockScenario {
        var hasCallScript: Bool { self == .callEnded || self == .callFailed }
    }

    extension ScenarioBackend {
        private static let maxLines = 2

        func runCallScript(_ scenario: MockScenario) {
            switch scenario {
            case .callEnded:
                schedule(after: 1.5) { backend in
                    backend.removeCalls { _ in true }
                }
            case .callFailed:
                schedule(after: 1.5) { backend in
                    backend.failDial(peer: "+1 555 0177", account: CallMocks.salesLine, status: 486)
                }
            default:
                break
            }
        }

        func executeCall(_ request: Request) throws(CoreFailure) -> JSONValue {
            switch request {
            case .callDial(let accountId, let target):
                return try dial(accountId: accountId, target: target)
            case .callAnswer(let callId):
                try answer(callId)
            case .callDecline(let callId, _), .callHangup(let callId):
                try hangUp(callId)
            case .callHold(let callId):
                try update(callId) { $0.media = .held }
            case .callResume(let callId):
                try resume(callId)
            case .callSetMute(let callId, let muted):
                try update(callId) { $0.muted = muted }
            case .callTransferBlind(let callId, let target):
                try startBlind(callId, target: target)
            case .callConsultStart(let callId, let accountId, let target):
                try startConsult(callId, accountId: accountId, target: target)
            case .callTransferComplete(let callId):
                try completeTransfer(callId)
            case .callConsultCancel(let callId):
                try cancelConsult(callId)
            case .callTransferRequestAccept(let id), .callTransferRequestReject(let id):
                try clearTransferRequest(id)
            case .directorySearch(let text, _, _):
                return try directoryResult(text)
            default:
                break
            }
            return .null
        }

        private func directoryResult(_ text: String) throws(CoreFailure) -> JSONValue {
            let needle = text.lowercased()
            let entries = CallMocks.directory.filter {
                $0.name.lowercased().contains(needle)
                    || $0.extensions.contains { $0.contains(needle) }
            }
            do {
                let page = WireDirectoryPage(entries: entries, nextCursor: nil)
                let data = try JSONEncoder().encode(page)
                var value = try JSONDecoder().decode(JSONValue.self, from: data)
                if case .object(var members) = value {
                    members["status"] = .string("ok")
                    value = .object(members)
                }
                return value
            } catch {
                throw CoreFailure.invalidResponse
            }
        }

        private func freeLine() throws(CoreFailure) -> Int {
            let used = Set(state.calls.map(\.line))
            guard let line = (1...Self.maxLines).first(where: { !used.contains($0) }) else {
                throw CoreFailure.code(.refused)
            }
            return line
        }

        private func newId() -> String {
            "mock-" + UUID().uuidString.prefix(8).lowercased()
        }

        private func heldOthers(except id: String) -> [WireCall] {
            state.calls.map { call in
                var call = call
                if call.id != id && call.phase == .established && call.media == .live {
                    call.media = .held
                }
                return call
            }
        }

        private func dial(accountId: String, target: String) throws(CoreFailure) -> JSONValue {
            guard state.accounts.contains(where: { $0.id == accountId }) else {
                throw CoreFailure.code(.notFound)
            }
            try checkTarget(target)
            let line = try freeLine()
            let id = newId()
            let now = CallMocks.nowMs()
            var calls = heldOthers(except: id)
            calls.append(
                WireCall(
                    id: id, line: line, accountId: accountId, direction: .outgoing, peer: target,
                    displayName: CallMocks.directory.first { $0.extensions.contains(target) }?.name,
                    phase: .calling, media: .live, remoteHold: false, muted: false, ending: false,
                    startedAtMs: now, answeredAtMs: nil,
                    transfer: WireTransfer(kind: .noTransfer, stage: nil, consultId: nil),
                    consultFor: nil, transferRequest: nil))
            try publish(.calls(calls))
            schedule(after: 0.6) { backend in
                backend.ring(id, target: target, account: accountId)
            }
            return .object(["callId": .string(id)])
        }

        private func ring(_ id: String, target: String, account: String) {
            do {
                try mutate(id) { $0.phase = .ringing }
            } catch {
                return
            }
            schedule(after: 1.4) { backend in
                backend.finishDial(id, target: target, account: account)
            }
        }

        private func finishDial(_ id: String, target: String, account: String) {
            if let status = [486, 404, 603].first(where: { target.hasSuffix(String($0)) }) {
                failDial(peer: target, account: account, status: status)
                return
            }
            do {
                let now = CallMocks.nowMs()
                try mutate(id) {
                    $0.phase = .established
                    $0.answeredAtMs = now
                }
            } catch {
                return
            }
        }

        func failDial(peer: String, account: String, status: Int) {
            do {
                try publish(.calls(state.calls.filter { $0.peer != peer }))
                let reason: WireCallFailureReason = status == 486 ? .busy : .rejected
                try publish(
                    .lastCallFailure(
                        WireCallFailure(
                            seq: (state.lastCallFailure?.seq ?? 0) + 1, peer: peer,
                            accountId: account, reason: reason, status: status)))
            } catch {
                return
            }
        }

        func removeCalls(where matches: (WireCall) -> Bool) {
            do {
                try publish(.calls(state.calls.filter { !matches($0) }))
            } catch {
                return
            }
        }

        private func mutate(_ id: String, _ change: (inout WireCall) -> Void) throws(CoreFailure) {
            guard state.calls.contains(where: { $0.id == id }) else {
                throw CoreFailure.code(.notFound)
            }
            var calls = state.calls
            for index in calls.indices where calls[index].id == id {
                change(&calls[index])
            }
            try publish(.calls(calls))
        }

        private func update(_ id: String, _ change: (inout WireCall) -> Void) throws(CoreFailure) {
            try mutate(id, change)
        }

        private func answer(_ id: String) throws(CoreFailure) {
            let now = CallMocks.nowMs()
            var calls = heldOthers(except: id)
            guard let index = calls.firstIndex(where: { $0.id == id }) else {
                throw CoreFailure.code(.notFound)
            }
            calls[index].phase = .established
            calls[index].media = .live
            calls[index].answeredAtMs = now
            try publish(.calls(calls))
        }

        private func resume(_ id: String) throws(CoreFailure) {
            var calls = heldOthers(except: id)
            guard let index = calls.firstIndex(where: { $0.id == id }) else {
                throw CoreFailure.code(.notFound)
            }
            calls[index].media = .live
            try publish(.calls(calls))
        }

        private func hangUp(_ id: String) throws(CoreFailure) {
            guard let call = state.calls.first(where: { $0.id == id }) else {
                throw CoreFailure.code(.notFound)
            }
            pending?.cancel()
            if let original = call.consultFor {
                try cancelConsult(original)
                return
            }
            try publish(.calls(state.calls.filter { $0.id != id && $0.consultFor != id }))
        }

        private func checkTarget(_ target: String) throws(CoreFailure) {
            guard DialTarget.acceptedByCore(target) else {
                throw CoreFailure.code(.invalidArgument)
            }
        }

        private func startBlind(_ id: String, target: String) throws(CoreFailure) {
            guard state.calls.contains(where: { $0.id == id }) else {
                throw CoreFailure.code(.notFound)
            }
            try checkTarget(target)
            try mutate(id) {
                $0.transfer = WireTransfer(kind: .blind, stage: .requested, consultId: nil)
            }
            schedule(after: 0.8) { backend in backend.advanceBlind(id, to: .trying, next: .ringing)
            }
        }

        private func advanceBlind(
            _ id: String, to stage: WireTransferStage, next: WireTransferStage?
        ) {
            do {
                try mutate(id) {
                    $0.transfer = WireTransfer(kind: .blind, stage: stage, consultId: nil)
                }
            } catch {
                return
            }
            if stage == .succeeded {
                schedule(after: 0.5) { backend in
                    backend.removeCalls { $0.id == id }
                }
            } else if let next {
                let after: WireTransferStage? = next == .ringing ? .succeeded : nil
                schedule(after: next == .succeeded ? 1.2 : 0.8) { backend in
                    backend.advanceBlind(id, to: next, next: after)
                }
            }
        }

        private func startConsult(_ id: String, accountId: String, target: String)
            throws(CoreFailure)
        {
            try checkTarget(target)
            let line = try freeLine()
            let legId = newId()
            var calls = state.calls
            for index in calls.indices where calls[index].id == id {
                calls[index].media = .held
                calls[index].transfer = WireTransfer(
                    kind: .consulting, stage: nil, consultId: legId)
            }
            calls.append(
                WireCall(
                    id: legId, line: line, accountId: accountId, direction: .outgoing, peer: target,
                    displayName: CallMocks.directory.first { $0.extensions.contains(target) }?.name,
                    phase: .calling, media: .live, remoteHold: false, muted: false, ending: false,
                    startedAtMs: CallMocks.nowMs(), answeredAtMs: nil,
                    transfer: WireTransfer(kind: .noTransfer, stage: nil, consultId: nil),
                    consultFor: id, transferRequest: nil))
            try publish(.calls(calls))
            schedule(after: 0.6) { backend in backend.establishLeg(legId) }
        }

        private func establishLeg(_ id: String) {
            do {
                let now = CallMocks.nowMs()
                try mutate(id) {
                    $0.phase = .established
                    $0.answeredAtMs = now
                }
            } catch {
                return
            }
        }

        private func completeTransfer(_ id: String) throws(CoreFailure) {
            try mutate(id) {
                $0.transfer = WireTransfer(
                    kind: .attended, stage: nil, consultId: $0.transfer.consultId)
            }
            schedule(after: 0.6) { backend in
                backend.removeCalls { $0.id == id || $0.consultFor == id }
            }
        }

        private func cancelConsult(_ id: String) throws(CoreFailure) {
            var calls = state.calls.filter { $0.consultFor != id }
            for index in calls.indices where calls[index].id == id {
                calls[index].media = .live
                calls[index].transfer = WireTransfer(kind: .noTransfer, stage: nil, consultId: nil)
            }
            try publish(.calls(calls))
        }

        private func clearTransferRequest(_ id: String) throws(CoreFailure) {
            var calls = state.calls
            for index in calls.indices where calls[index].transferRequest?.id == id {
                calls[index].transferRequest = nil
            }
            try publish(.calls(calls))
        }
    }
#endif
