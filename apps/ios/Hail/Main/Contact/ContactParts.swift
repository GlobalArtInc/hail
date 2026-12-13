import SwiftUI

enum Glyph {
    case arrowIn
    case arrowOut
    case close

    var pathData: String {
        switch self {
        case .arrowIn: "M17 7L7 17M7 9v8h8"
        case .arrowOut: "M7 17L17 7M9 7h8v8"
        case .close: "M6 6l12 12M18 6L6 18"
        }
    }
}

struct GlyphView: View {
    let glyph: Glyph
    var size: CGFloat = 16

    var body: some View {
        GlyphShape(glyph: glyph)
            .stroke(
                style: StrokeStyle(lineWidth: 1.75 * size / 24, lineCap: .round, lineJoin: .round)
            )
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

struct GlyphShape: Shape {
    let glyph: Glyph

    func path(in rect: CGRect) -> Path {
        let scale = min(rect.width, rect.height) / 24
        return SVGPath.path(glyph.pathData)
            .applying(CGAffineTransform(scaleX: scale, y: scale))
    }
}

struct PersonAvatar: View {
    let name: String
    let hasName: Bool
    let fontSize: CGFloat
    private let baseSide: CGFloat
    @ScaledMetric private var side: CGFloat

    init(name: String, hasName: Bool, diameter: CGFloat, fontSize: CGFloat) {
        self.name = name
        self.hasName = hasName
        self.fontSize = fontSize
        baseSide = diameter
        _side = ScaledMetric(wrappedValue: diameter, relativeTo: .body)
    }

    var body: some View {
        let initials = hasName ? PersonInitials.of(name) : ""
        Group {
            if initials.isEmpty {
                IconView(.user, size: baseSide * 0.5)
            } else {
                Text(initials)
                    .hailFont(fontSize, weight: .semibold, lineHeight: nil)
            }
        }
        .foregroundStyle(Color(.accent))
        .frame(width: min(side, baseSide * 1.6), height: min(side, baseSide * 1.6))
        .background(Color(.accentSoft), in: Circle())
        .accessibilityHidden(true)
    }
}
