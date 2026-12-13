public protocol CoreBackend: Sendable {
    func start() async throws(CoreFailure)
    func execute(_ request: Request) async throws(CoreFailure) -> JSONValue
    func subscribe() async throws(CoreFailure) -> AsyncStream<String>
    func shutdown() async
}

extension CoreBackend {
    public func execute<Value: Decodable>(
        _ request: Request,
        as type: Value.Type
    ) async throws(CoreFailure) -> Value {
        let result = try await execute(request)
        do {
            return try result.decoded(as: type)
        } catch {
            throw CoreFailure.invalidResponse
        }
    }
}
