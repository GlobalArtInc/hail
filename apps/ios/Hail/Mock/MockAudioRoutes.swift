#if DEBUG
    import HailModel
    import Observation

    @MainActor
    @Observable
    final class MockAudioRoutes: AudioRouteControlling {
        private(set) var snapshot = AudioRouteSnapshot(
            routes: [
                AudioRoute(id: "receiver", kind: .receiver, name: "iPhone"),
                AudioRoute(id: "speaker", kind: .speaker, name: "Speaker"),
                AudioRoute(id: "bluetooth", kind: .bluetooth, name: "AirPods"),
            ],
            currentId: "receiver")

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
#endif
