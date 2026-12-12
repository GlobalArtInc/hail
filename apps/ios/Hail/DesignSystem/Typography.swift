import SwiftUI

struct HailFont: ViewModifier {
    @ScaledMetric private var size: CGFloat
    private let weight: Font.Weight
    private let design: Font.Design
    private let lineHeight: CGFloat?

    init(size: CGFloat, weight: Font.Weight, design: Font.Design, lineHeight: CGFloat?) {
        _size = ScaledMetric(wrappedValue: size, relativeTo: .body)
        self.weight = weight
        self.design = design
        self.lineHeight = lineHeight
    }

    func body(content: Content) -> some View {
        content
            .font(.system(size: size, weight: weight, design: design))
            .lineSpacing(extraLineSpacing)
            .padding(.vertical, extraLineSpacing / 2)
    }

    private var extraLineSpacing: CGFloat {
        guard let lineHeight else {
            return 0
        }
        let natural: CGFloat = 1.19
        return max(0, size * (lineHeight - natural))
    }
}

extension View {
    func hailFont(
        _ size: CGFloat,
        weight: Font.Weight = .regular,
        design: Font.Design = .default,
        lineHeight: CGFloat? = 1.45
    ) -> some View {
        modifier(HailFont(size: size, weight: weight, design: design, lineHeight: lineHeight))
    }

    func hailBody() -> some View {
        hailFont(15, lineHeight: 1.45)
    }

    func hailSecondary() -> some View {
        hailFont(14, lineHeight: 1.45).foregroundStyle(Color(.text2))
    }

    func hailTitle() -> some View {
        hailFont(28, weight: .semibold, lineHeight: 1.25)
    }
}
