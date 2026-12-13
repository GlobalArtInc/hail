import HailModel
import SwiftUI

enum KeyToneContext: Equatable, Sendable {
    case idle
    case inCall
    case callPending

    init(calls: [WireCall]) {
        if calls.isEmpty {
            self = .idle
        } else if calls.contains(where: { $0.answeredAtMs != nil }) {
            self = .inCall
        } else {
            self = .callPending
        }
    }
}

@MainActor
protocol KeyTones: AnyObject {
    func play(_ key: Character)
}

extension EnvironmentValues {
    @Entry var keyTones: any KeyTones = SilentKeyTones()
}
