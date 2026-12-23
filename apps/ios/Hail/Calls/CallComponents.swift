import SwiftUI

enum CallSymbol {
    case icon(Icon)
    case glyph(CallGlyph)
}

struct CallSymbolView: View {
    let symbol: CallSymbol
    var size: CGFloat = 24

    var body: some View {
        switch symbol {
        case .icon(let icon): IconView(icon, size: size)
        case .glyph(let glyph): CallGlyphView(glyph, size: size)
        }
    }
}

struct CallAvatar: View {
    let initials: String
    var size: CGFloat = 88

    var body: some View {
        Text(initials)
            .font(.system(size: fontSize, weight: .semibold))
            .foregroundStyle(size >= 88 ? Color.indigo : Color(.accent))
            .frame(width: size, height: size)
            .background(size >= 88 ? Color(white: 0.94) : Color(.accentSoft), in: Circle())
            .background {
                if size >= 88 { Circle().fill(Color.white.opacity(0.09)).padding(-9) }
            }
            .accessibilityHidden(true)
    }

    private var fontSize: CGFloat {
        switch size {
        case 104: 36
        case 88: 28
        case 64: 24
        case 44: 17
        case 40: 15
        default: 14
        }
    }
}

struct CallControlButton: View {
    let symbol: CallSymbol
    let title: String
    var pressed = false
    var action: () -> Void

    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Button(action: action) {
            if typeSize.isAccessibilitySize {
                HStack(spacing: 16) {
                    circle
                    label
                    Spacer(minLength: 0)
                }
                .frame(maxWidth: .infinity, minHeight: 60)
            } else {
                VStack(spacing: 6) {
                    circle
                    label
                }
                .frame(width: 96)
            }
        }
        .buttonStyle(UndimmedButtonStyle())
        .accessibilityLabel(title)
        .accessibilityAddTraits(pressed ? [.isToggle, .isSelected] : [])
    }

    private var circle: some View {
        CallSymbolView(symbol: symbol)
            .foregroundStyle(foreground)
            .frame(width: 60, height: 60)
            .background(background, in: Circle())
    }

    private var label: some View {
        Text(title)
            .hailFont(14)
            .foregroundStyle(isEnabled ? Color(.text) : Color(.textDisabled))
            .multilineTextAlignment(.center)
            .lineLimit(2)
    }

    private var background: Color {
        guard isEnabled else {
            return Color(.surface2)
        }
        return pressed ? Color(.text) : Color(.text).opacity(0.13)
    }

    private var foreground: Color {
        guard isEnabled else {
            return Color(.textDisabled)
        }
        return pressed ? Color(.surface) : Color(.text)
    }
}

struct UndimmedButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.7 : 1)
    }
}

struct RoundCallButton: View {
    let symbol: CallSymbol
    let title: String
    let fill: Color
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(spacing: 6) {
                CallSymbolView(symbol: symbol, size: 28)
                    .foregroundStyle(Color.white)
                    .frame(width: 64, height: 64)
                    .background(fill, in: Circle())
                Text(title)
                    .hailFont(14)
                    .foregroundStyle(Color(.text))
                    .multilineTextAlignment(.center)
            }
            .frame(minWidth: 96)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title)
    }
}

enum CallPillKind {
    case success
    case warning
    case neutral

    var background: Color {
        switch self {
        case .success: Color(.successSoft)
        case .warning: Color(.warningSoft)
        case .neutral: Color(.surface2)
        }
    }

    var foreground: Color {
        switch self {
        case .success: Color(.success)
        case .warning: Color(.warning)
        case .neutral: Color(.text)
        }
    }
}

struct CallPill: View {
    let kind: CallPillKind
    let symbol: CallSymbol?
    let text: String
    var chevron = false

    var body: some View {
        HStack(spacing: 6) {
            if let symbol {
                CallSymbolView(symbol: symbol, size: 16)
            }
            Text(text)
                .hailFont(14, weight: .semibold, lineHeight: 1.2)
                .multilineTextAlignment(.center)
            if chevron {
                IconView(.chevronRight, size: 16)
            }
        }
        .foregroundStyle(kind.foreground)
        .padding(.leading, 10)
        .padding(.trailing, chevron ? 8 : 10)
        .frame(minHeight: 28)
        .background(kind.background, in: Capsule())
    }
}

struct CallHeaderBar: View {
    let title: String
    var prominent = false
    var leading: (label: String, action: () -> Void)?
    var trailing: (label: String, glyph: CallGlyph, action: () -> Void)?

    var body: some View {
        HStack(spacing: 0) {
            if let leading {
                Button(action: leading.action) {
                    IconView(.chevronDown)
                        .foregroundStyle(Color(.accent))
                        .frame(width: 44, height: 44)
                }
                .accessibilityLabel(leading.label)
            } else {
                Color.clear.frame(width: 44, height: 44)
            }
            Text(title)
                .hailFont(prominent ? 17 : 15, weight: prominent ? .semibold : .regular)
                .foregroundStyle(Color(.text))
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
                .accessibilityAddTraits(.isHeader)
            if let trailing {
                Button(action: trailing.action) {
                    CallGlyphView(trailing.glyph)
                        .foregroundStyle(Color(.accent))
                        .frame(width: 44, height: 44)
                }
                .accessibilityLabel(trailing.label)
            } else {
                Color.clear.frame(width: 44, height: 44)
            }
        }
        .padding(.horizontal, 4)
        .frame(minHeight: 44)
    }
}

extension EnvironmentValues {
    @Entry var callShortScreen = false
}

struct CallScrollPage<Content: View>: View {
    let content: (CGFloat) -> Content

    init(@ViewBuilder content: @escaping (CGFloat) -> Content) {
        self.content = content
    }

    var body: some View {
        GeometryReader { proxy in
            ScrollView {
                content(max(0, 34 - proxy.safeAreaInsets.bottom))
                    .environment(
                        \.callShortScreen,
                        proxy.size.height + proxy.safeAreaInsets.top + proxy.safeAreaInsets.bottom
                            < 700
                    )
                    .frame(minHeight: proxy.size.height, alignment: .top)
            }
            .scrollBounceBehavior(.basedOnSize)
        }
    }
}
