public actor MockBackend: CoreBackend {
    public typealias Handler = @Sendable (Request) -> Result<JSONValue, CoreFailure>

    public private(set) var executed: [Request] = []
    public private(set) var subscribeCount = 0
    public private(set) var startCount = 0
    public private(set) var shutdownCount = 0

    private var scripts: [[Message]]
    private let keepOpen: Bool
    private let startFailure: CoreFailure?
    private let handler: Handler
    private var live: AsyncStream<String>.Continuation?

    public init(
        subscriptions: [[Message]],
        keepOpen: Bool = false,
        startFailure: CoreFailure? = nil,
        handler: @escaping Handler = { _ in .success(.null) }
    ) {
        self.scripts = subscriptions
        self.keepOpen = keepOpen
        self.startFailure = startFailure
        self.handler = handler
    }

    public func start() async throws(CoreFailure) {
        startCount += 1
        if let startFailure {
            throw startFailure
        }
    }

    public func execute(_ request: Request) async throws(CoreFailure) -> JSONValue {
        executed.append(request)
        return try handler(request).get()
    }

    public func subscribe() async throws(CoreFailure) -> AsyncStream<String> {
        subscribeCount += 1
        guard !scripts.isEmpty else {
            throw CoreFailure.code(.unavailable)
        }
        let script = scripts.removeFirst()
        let (stream, continuation) = AsyncStream.makeStream(of: String.self)
        do {
            for message in script {
                continuation.yield(try message.jsonString())
            }
        } catch {
            throw CoreFailure.invalidResponse
        }
        if keepOpen {
            live?.finish()
            live = continuation
        } else {
            continuation.finish()
        }
        return stream
    }

    public func emit(_ message: Message) throws(CoreFailure) {
        guard let live else {
            throw CoreFailure.code(.unavailable)
        }
        do {
            live.yield(try message.jsonString())
        } catch {
            throw CoreFailure.invalidResponse
        }
    }

    public func shutdown() async {
        shutdownCount += 1
        live?.finish()
        live = nil
    }
}
