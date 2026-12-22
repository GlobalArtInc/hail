import Foundation

struct KeyPressFill: Equatable {
    static let fadeOutDuration: Double = 0.15

    let isHighlighted: Bool
    let reduceMotion: Bool

    var opacity: Double {
        isHighlighted ? 1 : 0
    }

    var fadeDuration: Double {
        isHighlighted || reduceMotion ? 0 : Self.fadeOutDuration
    }
}
