import HailModel
import SwiftUI

enum AudioRouteKind: Sendable, Equatable {
    case receiver
    case speaker
    case bluetooth
    case wired
    case other
}

struct AudioRoute: Identifiable, Equatable, Sendable {
    let id: String
    let kind: AudioRouteKind
    let name: String
}

struct AudioRouteSnapshot: Equatable, Sendable {
    var routes: [AudioRoute]
    var currentId: String?
}

@MainActor
protocol AudioRouteControlling: AnyObject {
    var snapshot: AudioRouteSnapshot { get }
    func setSpeaker(_ on: Bool) async throws(CoreFailure)
    func select(routeId: String) async throws(CoreFailure)
    func audioSessionDidActivate()
    func allCallsEnded()
}

extension AudioRouteControlling {
    func audioSessionDidActivate() {}

    func allCallsEnded() {}
}

extension EnvironmentValues {
    @Entry var audioRoutes: any AudioRouteControlling = UnavailableAudioRoutes()
}
