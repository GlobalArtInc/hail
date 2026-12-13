import Foundation
import HailModel
import Testing

@testable import HailCallFlow

@MainActor
final class SlowCore {
    private(set) var trace: [String] = []
    private(set) var outcomes: [CommandID: CommandOutcome] = [:]

    func run(_ request: Request) async throws(CoreFailure) -> JSONValue {
        trace.append("start \(request.command)")
        do {
            try await Task.sleep(for: request.command == "call_hangup" ? .milliseconds(40) : .zero)
        } catch {
            throw CoreFailure.code(.cancelled)
        }
        trace.append("end \(request.command)")
        guard request.command != "audio_session" else {
            throw CoreFailure.code(.invalidArgument)
        }
        return .string(request.command)
    }

    func record(_ id: CommandID, _ outcome: CommandOutcome) {
        outcomes[id] = outcome
    }
}

@MainActor
struct CommandSinkTests {
    @Test(.timeLimit(.minutes(1)))
    func commandsReachTheCoreOneAtATimeInOrderAndEveryAnswerComesBack() async throws {
        let core = SlowCore()
        let (answers, answered) = AsyncStream.makeStream(of: CommandID.self)
        let sink = OrderedCommandSink { request throws(CoreFailure) in
            try await core.run(request)
        }
        sink.connect { id, outcome in
            core.record(id, outcome)
            answered.yield(id)
        }
        sink.send(.request(.callHangup(callId: "c1")), id: CommandID(value: 1))
        sink.send(.audioSession(active: true), id: CommandID(value: 2))
        sink.send(.request(.callAnswer(callId: "c2")), id: CommandID(value: 3))
        for await _ in answers.prefix(3) {}
        #expect(
            core.trace == [
                "start call_hangup", "end call_hangup", "start audio_session", "end audio_session",
                "start call_answer", "end call_answer",
            ])
        #expect(
            core.outcomes == [
                CommandID(value: 1): .succeeded(.string("call_hangup")),
                CommandID(value: 2): .failed(.code(.invalidArgument)),
                CommandID(value: 3): .succeeded(.string("call_answer")),
            ])
    }
}
