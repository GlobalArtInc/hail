import SwiftUI

enum SettingsGlyph {
    case bellOff
    case globe
    case shield
    case trash
    case plus
    case external
    case download
    case wifi
    case cellular
    case ethernet

    var pathData: String {
        switch self {
        case .bellOff:
            "M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 21h4M3 3l18 18"
        case .globe:
            "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"
        case .shield:
            "M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6z"
        case .trash:
            "M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"
        case .plus:
            "M12 5v14M5 12h14"
        case .external:
            "M14 4h6v6M20 4l-9 9M18 14v6H4V6h6"
        case .download:
            "M12 4v11M7 10l5 5 5-5M5 20h14"
        case .wifi:
            "M2 9a15 15 0 0 1 20 0M5 12.5a10 10 0 0 1 14 0M8.5 16a5 5 0 0 1 7 0M12 19.5h.01"
        case .cellular:
            "M4 20v-3M9 20v-7M14 20V9M19 20V4"
        case .ethernet:
            "M4 6h16v8H4zM8 14v4M12 14v4M16 14v4"
        }
    }
}

struct GlyphShape: Shape {
    let glyph: SettingsGlyph

    func path(in rect: CGRect) -> Path {
        let scale = min(rect.width, rect.height) / 24
        return SVGPath.path(glyph.pathData)
            .applying(CGAffineTransform(scaleX: scale, y: scale))
    }
}

struct GlyphView: View {
    let glyph: SettingsGlyph
    var size: CGFloat = 24

    init(_ glyph: SettingsGlyph, size: CGFloat = 24) {
        self.glyph = glyph
        self.size = size
    }

    var body: some View {
        GlyphShape(glyph: glyph)
            .stroke(
                style: StrokeStyle(lineWidth: 1.75 * size / 24, lineCap: .round, lineJoin: .round)
            )
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}
