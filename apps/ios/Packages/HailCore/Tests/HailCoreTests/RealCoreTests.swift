import Foundation
import HailCoreFFI
import Testing

func within<T: Sendable>(
    _ seconds: Double,
    _ work: @escaping @Sendable () async -> T?
) async -> T? {
    await withTaskGroup(of: T?.self) { group in
        group.addTask { await work() }
        group.addTask {
            try? await Task.sleep(for: .seconds(seconds))
            return nil
        }
        let found = await group.next() ?? nil
        group.cancelAll()
        return found
    }
}

final class Messages: StateListener {
    let stream: AsyncStream<String>
    private let continuation: AsyncStream<String>.Continuation
    private let closings: AsyncStream<Void>
    private let closing: AsyncStream<Void>.Continuation

    init() {
        (stream, continuation) = AsyncStream.makeStream(of: String.self)
        (closings, closing) = AsyncStream.makeStream(of: Void.self)
    }

    func onMessage(message: String) {
        continuation.yield(message)
    }

    func onClosed() {
        closing.yield(())
        closing.finish()
        continuation.finish()
    }

    func first(within seconds: Double, where accepted: @escaping @Sendable (String) -> Bool)
        async -> String?
    {
        let stream = self.stream
        return await within(seconds) {
            for await message in stream where accepted(message) {
                return message
            }
            return nil
        }
    }

    func closed(within seconds: Double) async -> Bool {
        let closings = self.closings
        return await within(seconds) {
            for await _ in closings {
                return true
            }
            return nil
        } ?? false
    }
}

final class Discard: LogWriter {
    func write(record: String) {}
}

func object(_ text: String) -> [String: Any] {
    let data = Data(text.utf8)
    return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
}

func temporaryDirectory() -> URL {
    FileManager.default.temporaryDirectory
        .appending(path: "hail-core-tests-\(UUID().uuidString)", directoryHint: .isDirectory)
}

func launch(in directory: URL) async throws -> HailCore {
    try await startCore(
        settings: CoreSettings(
            dataDir: directory.path(percentEncoded: false),
            appVersion: "0.0.1",
            sipCaFiles: [],
            allowLoopbackHttp: false
        ),
        log: Discard(),
        browser: nil
    )
}

func withCore<T>(in directory: URL, _ body: (HailCore) async throws -> T) async throws -> T {
    let core = try await launch(in: directory)
    let result: T
    do {
        result = try await body(core)
    } catch {
        try? await core.shutdown()
        throw error
    }
    try await core.shutdown()
    return result
}

func code(of work: () async throws -> Void) async -> String? {
    do {
        try await work()
        return nil
    } catch CoreError.Code(let code) {
        return code
    } catch {
        return "unexpected: \(error)"
    }
}

@Suite(.serialized)
struct RealCoreTests {
    @Test func theFirstMessageIsASnapshotWithRevisionOneAndShutdownClosesTheStream() async throws {
        let directory = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: directory) }
        let messages = Messages()
        let first = try await withCore(in: directory) { core in
            try await core.subscribe(listener: messages)
            return await messages.first(within: 10) { _ in true }
        }
        let message = object(try #require(first))
        #expect(message["type"] as? String == "snapshot")
        #expect(message["rev"] as? Int == 1)
        let state = message["state"] as? [String: Any]
        let secretStore = state?["secretStore"] as? [String: Any]
        #expect(secretStore?["backend"] as? String == "ephemeral")
        #expect(await messages.closed(within: 10))
    }

    @Test func discoveryOfAClosedPortEndsInASignInSliceWithAFailure() async throws {
        let directory = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: directory) }
        let (answer, failed) = try await withCore(in: directory) { core in
            let messages = Messages()
            try await core.subscribe(listener: messages)
            let request = #"{"cmd":"signin_discover","args":{"address":"127.0.0.1:9"}}"#
            let answer = try await core.execute(request: request)
            let failed = await messages.first(within: 30) { text in
                let message = object(text)
                let value = message["value"] as? [String: Any]
                return message["type"] as? String == "slice"
                    && message["slice"] as? String == "signIn"
                    && value?["failure"] is String
            }
            return (answer, failed)
        }
        #expect(answer == "null")
        #expect(failed != nil)
    }

    @Test func aRequestThatIsNotJsonIsAnInvalidArgument() async throws {
        let directory = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: directory) }
        let broken = try await withCore(in: directory) { core in
            await code { _ = try await core.execute(request: #"{"cmd":"core_status""#) }
        }
        #expect(broken == "invalid_argument")
    }

    @Test func aBrowserCallbackWithoutABrowserStepIsRefused() async throws {
        let directory = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: directory) }
        let refused = try await withCore(in: directory) { core in
            await code {
                try await core.browserCallback(
                    url: "dev.globalart.hail:/oauth/callback?code=c&state=s&iss=x")
            }
        }
        #expect(refused == "refused")
    }

    @Test func diagnosticsGoIntoANewlyNamedFileInAnExistingDirectoryOnly() async throws {
        let directory = temporaryDirectory()
        let out = temporaryDirectory()
        defer {
            try? FileManager.default.removeItem(at: directory)
            try? FileManager.default.removeItem(at: out)
        }
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        let path = out.path(percentEncoded: false)
        let (first, second, refused) = try await withCore(in: directory) { core in
            let first = try await core.exportDiagnostics(directory: path)
            let second = try await core.exportDiagnostics(directory: path)
            var refused: [String?] = []
            for candidate in ["relative", path + first, path + "missing"] {
                refused.append(
                    await code { _ = try await core.exportDiagnostics(directory: candidate) })
            }
            return (first, second, refused)
        }
        #expect(first.hasPrefix("hail-diagnostics-") && first.hasSuffix(".tar"))
        #expect(second.hasPrefix("hail-diagnostics-") && second != first)
        let names = try FileManager.default.contentsOfDirectory(atPath: path).sorted()
        #expect(names == [first, second].sorted())
        #expect(refused == ["invalid_argument", "invalid_argument", "invalid_argument"])
    }

    @Test func aSecondCoreIsRefusedAndAfterShutdownTheCoreIsStopping() async throws {
        let directory = temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: directory) }
        let core = try await launch(in: directory)
        let second = await code { _ = try await launch(in: temporaryDirectory()) }
        try await core.shutdown()
        let request = await code { _ = try await core.execute(request: #"{"cmd":"core_status"}"#) }
        let subscribe = await code { try await core.subscribe(listener: Messages()) }
        let again = try await launch(in: directory)
        try await again.shutdown()
        #expect(second == "refused")
        #expect(request == "stopping")
        #expect(subscribe == "stopping")
    }
}
