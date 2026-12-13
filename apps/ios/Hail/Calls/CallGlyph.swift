import SwiftUI

enum CallGlyph {
    case mic
    case micOff
    case speaker
    case bluetooth
    case headphones
    case pause
    case plus
    case transfer
    case swap
    case phoneDown
    case more
    case activity
    case download
    case edit

    private static let phonePath =
        "M5 4h4l2 5-2.5 1.5a11 11 0 0 0 5 5L15 13l5 2v4a2 2 0 0 1-2 2A16 16 0 0 1 3 6a2 2 0 0 1 2-2z"

    fileprivate var pathData: String {
        switch self {
        case .mic:
            "M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM19 11a7 7 0 0 1-14 0M12 18v3"
        case .micOff:
            "M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM19 11a7 7 0 0 1-14 0M12 18v3M4 4l16 16"
        case .speaker:
            "M4 9v6h4l5 4V5L8 9H4zM16 9a4 4 0 0 1 0 6M19 6a8 8 0 0 1 0 12"
        case .bluetooth:
            "M7 7l10 10-5 4V3l5 4L7 17"
        case .headphones:
            "M4 15v-3a8 8 0 0 1 16 0v3M4 15h3v5H4zM17 15h3v5h-3z"
        case .pause:
            "M8 5v14M16 5v14"
        case .plus:
            "M12 5v14M5 12h14"
        case .transfer:
            "M16 3l4 4-4 4M20 7H4M8 21l-4-4 4-4M4 17h16"
        case .swap:
            "M7 20V4M4 7l3-3 3 3M17 4v16M14 17l3 3 3-3"
        case .phoneDown:
            Self.phonePath
        case .more:
            "M5 11h2v2H5zM11 11h2v2h-2zM17 11h2v2h-2z"
        case .activity:
            "M3 12h4l3-7 4 14 3-7h4"
        case .download:
            "M12 4v11M7 10l5 5 5-5M5 20h14"
        case .edit:
            "M4 20h4L19 9l-4-4L4 16zM13.5 6.5l4 4"
        }
    }

    fileprivate var rotation: Double {
        self == .phoneDown ? 135 : 0
    }
}

struct CallGlyphShape: Shape {
    let glyph: CallGlyph

    func path(in rect: CGRect) -> Path {
        let scale = min(rect.width, rect.height) / 24
        var path = SVGPath.path(glyph.pathData)
        if glyph.rotation != 0 {
            let turn = CGAffineTransform(translationX: 12, y: 12)
                .rotated(by: glyph.rotation * .pi / 180)
                .translatedBy(x: -12, y: -12)
            path = path.applying(turn)
        }
        return path.applying(CGAffineTransform(scaleX: scale, y: scale))
    }
}

struct CallGlyphView: View {
    let glyph: CallGlyph
    var size: CGFloat = 24

    init(_ glyph: CallGlyph, size: CGFloat = 24) {
        self.glyph = glyph
        self.size = size
    }

    var body: some View {
        CallGlyphShape(glyph: glyph)
            .stroke(
                style: StrokeStyle(lineWidth: 1.75 * size / 24, lineCap: .round, lineJoin: .round)
            )
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}
