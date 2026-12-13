import SwiftUI

struct PrimaryButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .hailFont(16, weight: .medium)
            .foregroundStyle(isEnabled ? Color.white : Color(.textDisabled))
            .frame(maxWidth: .infinity, minHeight: 48)
            .background(
                isEnabled ? Color(.accentSolid) : Color(.surface2),
                in: RoundedRectangle(cornerRadius: 8)
            )
            .opacity(configuration.isPressed ? 0.85 : 1)
    }
}

struct DangerButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .hailFont(16, weight: .medium)
            .foregroundStyle(Color.white)
            .frame(maxWidth: .infinity, minHeight: 48)
            .background(Color(.dangerSolid), in: RoundedRectangle(cornerRadius: 8))
            .opacity(configuration.isPressed ? 0.85 : 1)
    }
}

struct SecondaryButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .hailFont(16, weight: .medium)
            .foregroundStyle(isEnabled ? Color(.text) : Color(.textDisabled))
            .frame(maxWidth: .infinity, minHeight: 48)
            .overlay(
                RoundedRectangle(cornerRadius: 8)
                    .strokeBorder(Color(.borderStrong), lineWidth: 1)
            )
            .contentShape(RoundedRectangle(cornerRadius: 8))
            .opacity(configuration.isPressed ? 0.7 : 1)
    }
}

struct LinkButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .hailFont(15, weight: .semibold)
            .foregroundStyle(Color(.accent))
            .frame(maxWidth: .infinity, minHeight: 44)
            .contentShape(Rectangle())
            .opacity(configuration.isPressed ? 0.6 : 1)
    }
}

struct AppLogo: View {
    var body: some View {
        Text(verbatim: "h")
            .hailFont(28, weight: .bold)
            .foregroundStyle(Color.white)
            .frame(width: 56, height: 56)
            .background(Color(.accentSolid), in: RoundedRectangle(cornerRadius: 12))
            .accessibilityHidden(true)
    }
}

struct VersionFooter: View {
    var body: some View {
        Text(L10n.format("ios.signin.version", AppVersion.marketing))
            .hailSecondary()
            .frame(maxWidth: .infinity)
            .padding(.top, 8)
    }
}

enum AppVersion {
    static var marketing: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
    }
}

struct ServerChip: View {
    let domain: String
    var trusted = true
    var encrypted = true
    var onCard = false

    private var secure: Bool { trusted && encrypted }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L10n.string("ios.signin.server_chip"))
                .hailSecondary()
            HStack(spacing: 8) {
                IconView(secure ? .lock : .lockOpen, size: 16)
                    .foregroundStyle(secure ? Color(.success) : Color(.warning))
                VStack(alignment: .leading, spacing: 0) {
                    Text(verbatim: domain)
                        .hailFont(15, design: .monospaced)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    if !encrypted {
                        Text(L10n.string("ios.signin.server_chip.plain"))
                            .hailFont(14, weight: .semibold)
                            .foregroundStyle(Color(.warning))
                    }
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, encrypted ? 0 : 4)
            .frame(minHeight: 44)
            .background(background, in: RoundedRectangle(cornerRadius: 8))
        }
        .accessibilityElement(children: .combine)
    }

    private var background: Color {
        if !encrypted {
            return Color(.warningSoft)
        }
        return onCard ? Color(.surface) : Color(.surface2)
    }
}

enum BannerKind {
    case info
    case warning
    case error

    var background: Color {
        switch self {
        case .info: Color(.accentSoft)
        case .warning: Color(.warningSoft)
        case .error: Color(.dangerSoft)
        }
    }

    var tint: Color {
        switch self {
        case .info: Color(.accent)
        case .warning: Color(.warning)
        case .error: Color(.danger)
        }
    }

    var icon: Icon {
        switch self {
        case .info: .info
        case .warning: .warning
        case .error: .alert
        }
    }
}

struct Banner<Body: View>: View {
    let kind: BannerKind
    let title: String?
    let content: Body

    init(kind: BannerKind, title: String? = nil, @ViewBuilder content: () -> Body) {
        self.kind = kind
        self.title = title
        self.content = content()
    }

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            IconView(kind.icon, size: 20)
                .foregroundStyle(kind.tint)
            VStack(alignment: .leading, spacing: 0) {
                if let title {
                    Text(title)
                        .hailFont(15, weight: .semibold, lineHeight: 1.45)
                }
                content
                    .hailFont(title == nil ? 15 : 14, lineHeight: 1.45)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(12)
        .background(kind.background, in: RoundedRectangle(cornerRadius: 12))
        .accessibilityElement(children: .combine)
    }
}

struct DevBanner: View {
    var body: some View {
        HStack(spacing: 8) {
            Text(L10n.string("ios.common.dev_badge"))
                .hailFont(13, weight: .bold)
                .padding(.horizontal, 7.5)
                .overlay(
                    RoundedRectangle(cornerRadius: 6).strokeBorder(Color.white, lineWidth: 1.5))
            Text(L10n.string("ios.banner.dev"))
                .hailFont(14, weight: .semibold, lineHeight: 1.45)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .foregroundStyle(Color.white)
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background { Rectangle().fill(Color(.dev)) }
        .accessibilityElement(children: .combine)
    }
}

struct SecretStoreBanner: View {
    var body: some View {
        Banner(kind: .warning, title: L10n.string("ios.secret_store.ephemeral.title")) {
            Text(L10n.string("ios.secret_store.ephemeral.body"))
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
    }
}

struct EmptyState: View {
    let icon: Icon
    var tint: Color = Color(.accent)
    var soft: Color = Color(.accentSoft)
    let title: String
    var message: String?
    var actionTitle: String?
    var note: String?
    var actionEnabled = true
    var action: () -> Void = {}

    var body: some View {
        VStack(spacing: 8) {
            IconView(icon)
                .foregroundStyle(tint)
                .frame(width: 56, height: 56)
                .background(soft, in: Circle())
            Text(title)
                .hailFont(17, weight: .semibold, lineHeight: 1.45)
                .padding(.top, 4)
                .multilineTextAlignment(.center)
            if let message {
                Text(message)
                    .hailBody()
                    .foregroundStyle(Color(.text2))
                    .multilineTextAlignment(.center)
            }
            if let actionTitle {
                Button(actionTitle, action: action)
                    .buttonStyle(CompactSecondaryButtonStyle())
                    .disabled(!actionEnabled)
                    .opacity(actionEnabled ? 1 : 0.6)
                    .padding(.top, 8)
            }
            if let note {
                Text(note)
                    .hailSecondary()
                    .multilineTextAlignment(.center)
            }
        }
        .padding(.horizontal, 32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

struct CompactSecondaryButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .hailFont(15, weight: .medium)
            .foregroundStyle(Color(.text))
            .padding(.horizontal, 20)
            .frame(minHeight: 44)
            .overlay(
                RoundedRectangle(cornerRadius: 8)
                    .strokeBorder(Color(.borderStrong), lineWidth: 1)
            )
            .contentShape(RoundedRectangle(cornerRadius: 8))
            .opacity(configuration.isPressed ? 0.7 : 1)
    }
}

struct ScrollingPage<Content: View>: View {
    let showsFooter: Bool
    let content: Content

    init(showsFooter: Bool = false, @ViewBuilder content: () -> Content) {
        self.showsFooter = showsFooter
        self.content = content()
    }

    var body: some View {
        GeometryReader { proxy in
            ScrollView {
                VStack(spacing: 0) {
                    content
                    if showsFooter {
                        VersionFooter()
                    }
                }
                .frame(minHeight: proxy.size.height, alignment: .top)
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollDismissesKeyboard(.interactively)
        }
    }
}

struct MonospacedText: View {
    let text: String
    let segments: [String]
    @ScaledMetric(relativeTo: .body) private var size: CGFloat = 14

    var body: some View {
        Text(attributed)
    }

    private var attributed: AttributedString {
        var joined = text
        var unbreakable: [String] = []
        for segment in segments {
            let glued = segment.map(String.init).joined(separator: "\u{2060}")
            joined = joined.replacingOccurrences(of: segment, with: glued)
            unbreakable.append(glued)
        }
        var result = AttributedString(joined)
        for glued in unbreakable {
            if let range = result.range(of: glued) {
                result[range].font = .system(size: size, design: .monospaced)
                result[range].foregroundColor = Color(.text)
            }
        }
        return result
    }
}
