import Foundation
import HailCoreFFI
import HailModel
import Testing

struct RealCoreStartTests {
    @Test func theRealCoreRunsWithTheReleaseTrust() async throws {
        let manager = FileManager.default
        let directory = manager.temporaryDirectory.appending(
            path: "hail-\(UUID().uuidString)", directoryHint: .isDirectory)
        try manager.createDirectory(at: directory, withIntermediateDirectories: true)
        let settings = CoreEnvironment.settings(
            directory: directory, trust: CoreEnvironment.releaseTrust)
        let session = CoreSession(startLimit: RustBackend.defaultStartLimit) {
            do {
                return .success(
                    try await startCore(settings: settings, log: CoreLog(), browser: nil))
            } catch {
                return .failure(CoreFailure.from(error))
            }
        }
        let snapshot = await Task { try await Self.firstSnapshot(session) }.result
        await session.shutdown()
        try manager.removeItem(at: directory)
        #expect(settings.sipCaFiles.isEmpty && !settings.allowLoopbackHttp)
        let status = try snapshot.get().core.status
        #expect(status == .running)
    }

    private static func firstSnapshot(_ session: CoreSession) async throws -> WireState {
        try await session.start()
        for await text in try await session.subscribe() {
            guard case .snapshot(_, let state) = try Message(json: text) else {
                throw CoreFailure.invalidResponse
            }
            return state
        }
        throw CoreFailure.streamEnded
    }
}
