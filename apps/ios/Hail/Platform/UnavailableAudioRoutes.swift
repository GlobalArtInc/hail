import HailModel

@MainActor
final class UnavailableAudioRoutes: AudioRouteControlling {
    let snapshot = AudioRouteSnapshot(routes: [], currentId: nil)

    nonisolated init() {}

    func setSpeaker(_ on: Bool) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }

    func select(routeId: String) async throws(CoreFailure) {
        throw CoreFailure.code(.unavailable)
    }
}
