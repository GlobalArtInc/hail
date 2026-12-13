import HailModel

@MainActor
public final class OrderedCommandSink: CommandSink {
    public typealias Execute = @MainActor @Sendable (Request) async throws(CoreFailure) -> JSONValue
    public typealias Deliver = @MainActor @Sendable (CommandID, CommandOutcome) -> Void

    private struct Queued: Sendable {
        let command: CoreCommand
        let id: CommandID
    }

    private let queue: AsyncStream<Queued>.Continuation
    private let outlet: Outlet

    public init(execute: @escaping Execute) {
        let (stream, queue) = AsyncStream.makeStream(of: Queued.self)
        let outlet = Outlet()
        self.queue = queue
        self.outlet = outlet
        Task { @MainActor in
            for await item in stream {
                let outcome: CommandOutcome
                do throws(CoreFailure) {
                    outcome = .succeeded(try await execute(item.command.coreRequest))
                } catch {
                    outcome = .failed(error)
                }
                outlet.deliver(item.id, outcome)
            }
        }
    }

    deinit {
        queue.finish()
    }

    public func connect(_ deliver: @escaping Deliver) {
        outlet.connect(deliver)
    }

    public func send(_ command: CoreCommand, id: CommandID) {
        guard case .terminated = queue.yield(Queued(command: command, id: id)) else {
            return
        }
        let outlet = outlet
        Task { @MainActor in
            outlet.deliver(id, .failed(.code(.unavailable)))
        }
    }
}

@MainActor
private final class Outlet {
    private var target: OrderedCommandSink.Deliver?
    private var held: [(CommandID, CommandOutcome)] = []

    func connect(_ deliver: @escaping OrderedCommandSink.Deliver) {
        target = deliver
        let waiting = held
        held.removeAll()
        for (id, outcome) in waiting {
            deliver(id, outcome)
        }
    }

    func deliver(_ id: CommandID, _ outcome: CommandOutcome) {
        guard let target else {
            held.append((id, outcome))
            return
        }
        target(id, outcome)
    }
}

extension CoreCommand {
    fileprivate var coreRequest: Request {
        switch self {
        case .request(let request): request
        case .audioSession(let active): .audioSession(active: active)
        }
    }
}
