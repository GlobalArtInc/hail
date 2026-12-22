import HailModel
import SwiftUI

struct SettingsScreen<Content: View>: View {
    let title: String
    var background = Color(.bg)
    let content: Content

    init(title: String, background: Color = Color(.bg), @ViewBuilder content: () -> Content) {
        self.title = title
        self.background = background
        self.content = content()
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                Text(title)
                    .hailTitle()
                    .accessibilityAddTraits(.isHeader)
                    .padding(.horizontal, 16)
                    .padding(.bottom, 12)
                VStack(alignment: .leading, spacing: 20) {
                    content
                }
                .padding(.horizontal, 16)
                .padding(.bottom, 34)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .scrollBounceBehavior(.basedOnSize)
        .background(background.ignoresSafeArea())
        .navigationBarTitleDisplayMode(.inline)
    }
}

struct SettingsSection<Content: View>: View {
    var heading: String?
    var lockedHeading = false
    var footnote: String?
    let content: Content

    init(
        heading: String? = nil, lockedHeading: Bool = false, footnote: String? = nil,
        @ViewBuilder content: () -> Content
    ) {
        self.heading = heading
        self.lockedHeading = lockedHeading
        self.footnote = footnote
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let heading {
                HStack(spacing: 8) {
                    if lockedHeading {
                        IconView(.lock, size: 16)
                    }
                    Text(heading)
                        .hailFont(14, weight: .semibold)
                }
                .foregroundStyle(Color(.text2))
                .padding(.horizontal, 16)
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isHeader)
            }
            VStack(spacing: 0) {
                content
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color(.surface), in: RoundedRectangle(cornerRadius: 12))
            .clipShape(RoundedRectangle(cornerRadius: 12))
            if let footnote {
                Text(footnote)
                    .hailSecondary()
                    .padding(.horizontal, 16)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

struct SettingsDivider: View {
    var body: some View {
        Rectangle()
            .fill(Color(.border))
            .frame(height: 1)
            .accessibilityHidden(true)
    }
}

struct RowGlyph: View {
    let icon: Icon?
    let glyph: Glyph?
    var tint = Color(.accent)

    init(_ icon: Icon, tint: Color = Color(.accent)) {
        self.icon = icon
        glyph = nil
        self.tint = tint
    }

    init(_ glyph: Glyph, tint: Color = Color(.accent)) {
        icon = nil
        self.glyph = glyph
        self.tint = tint
    }

    var body: some View {
        Group {
            if let icon {
                IconView(icon, size: 20)
            } else if let glyph {
                GlyphView(glyph, size: 20)
            }
        }
        .foregroundStyle(tint)
    }
}

struct SettingsRowLabel<Trailing: View>: View {
    var leading: RowGlyph?
    let title: String
    var subtitle: String?
    var monospacedSubtitle = false
    var keepsSubtitleOnOneLine = false
    var value: String?
    var showsChevron = true
    var titleColor = Color(.text)
    var titleWeight = Font.Weight.regular
    let trailing: Trailing

    init(
        leading: RowGlyph? = nil, title: String, subtitle: String? = nil,
        monospacedSubtitle: Bool = false, keepsSubtitleOnOneLine: Bool = false,
        value: String? = nil, showsChevron: Bool = true,
        titleColor: Color = Color(.text), titleWeight: Font.Weight = .regular,
        @ViewBuilder trailing: () -> Trailing
    ) {
        self.leading = leading
        self.title = title
        self.subtitle = subtitle
        self.monospacedSubtitle = monospacedSubtitle
        self.keepsSubtitleOnOneLine = keepsSubtitleOnOneLine
        self.value = value
        self.showsChevron = showsChevron
        self.titleColor = titleColor
        self.titleWeight = titleWeight
        self.trailing = trailing()
    }

    var body: some View {
        HStack(spacing: 12) {
            if let leading {
                leading
            }
            VStack(alignment: .leading, spacing: 0) {
                Text(title)
                    .hailFont(15, weight: titleWeight)
                    .foregroundStyle(titleColor)
                if let subtitle {
                    Text(subtitle)
                        .hailFont(14, design: monospacedSubtitle ? .monospaced : .default)
                        .foregroundStyle(Color(.text2))
                        .fixedSize(horizontal: keepsSubtitleOnOneLine, vertical: true)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .fixedSize(horizontal: false, vertical: true)
            trailing
            if let value {
                Text(value)
                    .hailSecondary()
                    .multilineTextAlignment(.trailing)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if showsChevron {
                IconView(.chevronRight, size: 16)
                    .foregroundStyle(Color(.text2))
            }
        }
        .padding(.leading, 16)
        .padding(.trailing, 12)
        .frame(minHeight: subtitle == nil ? 48 : 60)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }
}

extension SettingsRowLabel where Trailing == EmptyView {
    init(
        leading: RowGlyph? = nil, title: String, subtitle: String? = nil,
        monospacedSubtitle: Bool = false, keepsSubtitleOnOneLine: Bool = false,
        value: String? = nil, showsChevron: Bool = true,
        titleColor: Color = Color(.text), titleWeight: Font.Weight = .regular
    ) {
        self.init(
            leading: leading, title: title, subtitle: subtitle,
            monospacedSubtitle: monospacedSubtitle, keepsSubtitleOnOneLine: keepsSubtitleOnOneLine,
            value: value, showsChevron: showsChevron,
            titleColor: titleColor, titleWeight: titleWeight
        ) { EmptyView() }
    }
}

struct ValueRow<Value: View>: View {
    let label: String
    let value: Value
    @Environment(\.dynamicTypeSize) private var typeSize

    init(label: String, @ViewBuilder value: () -> Value) {
        self.label = label
        self.value = value()
    }

    var body: some View {
        Group {
            if typeSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 2) {
                    caption
                    value
                }
            } else {
                HStack(alignment: .firstTextBaseline, spacing: 12) {
                    caption
                    Spacer(minLength: 0)
                    value
                        .multilineTextAlignment(.trailing)
                        .layoutPriority(1)
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .frame(minHeight: 48)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    private var caption: some View {
        Text(label)
            .hailSecondary()
            .fixedSize(horizontal: false, vertical: true)
    }
}

extension ValueRow where Value == Text {
    init(label: String, text: String, monospaced: Bool = false) {
        self.init(label: label) {
            Text(text)
                .font(.system(size: 14, design: monospaced ? .monospaced : .default))
        }
    }
}

struct StatusBadge: View {
    let status: WireAccountStatus

    var body: some View {
        HStack(spacing: 4) {
            IconView(icon, size: 14)
            Text(L10n.string(titleKey))
                .hailFont(14, weight: .semibold, lineHeight: nil)
                .fixedSize(horizontal: false, vertical: true)
        }
        .foregroundStyle(foreground)
        .padding(.horizontal, 8)
        .frame(minHeight: 24)
        .background(background, in: Capsule())
        .accessibilityElement(children: .combine)
    }

    private var titleKey: String {
        switch status {
        case .registered: "ios.accounts.status.registered"
        case .registering: "ios.accounts.status.registering"
        case .failed: "ios.accounts.status.failed"
        case .waitingNetwork: "ios.accounts.status.waiting"
        case .offByPolicy: "ios.accounts.status.off"
        case .unknown: "ios.accounts.status.update"
        }
    }

    private var icon: Icon {
        switch status {
        case .registered: .check
        case .registering: .clock
        case .failed, .unknown: .warning
        case .waitingNetwork: .wifiOff
        case .offByPolicy: .lock
        }
    }

    private var foreground: Color {
        switch status {
        case .registered: Color(.success)
        case .registering: Color(.accent)
        case .failed: Color(.danger)
        case .waitingNetwork, .offByPolicy: Color(.text2)
        case .unknown: Color(.warning)
        }
    }

    private var background: Color {
        switch status {
        case .registered: Color(.successSoft)
        case .registering: Color(.accentSoft)
        case .failed: Color(.dangerSoft)
        case .waitingNetwork, .offByPolicy: Color(.surface2)
        case .unknown: Color(.warningSoft)
        }
    }
}

struct Callout: View {
    let kind: BannerKind
    var leading: RowGlyph?
    let title: String
    let message: String

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            if let leading {
                leading
                    .foregroundStyle(kind.tint)
            } else {
                IconView(kind.icon, size: 20)
                    .foregroundStyle(kind.tint)
            }
            VStack(alignment: .leading, spacing: 0) {
                Text(title)
                    .hailFont(15, weight: .semibold)
                    .accessibilityAddTraits(.isHeader)
                Text(message)
                    .hailFont(14)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .fixedSize(horizontal: false, vertical: true)
        }
        .padding(12)
        .background(kind.background, in: RoundedRectangle(cornerRadius: 12))
        .accessibilityElement(children: .combine)
    }
}

struct FailureCallout: View {
    var body: some View {
        Callout(
            kind: .error,
            title: L10n.string("ios.error.command_failed.title"),
            message: L10n.string("ios.error.command_failed.body"))
    }
}

struct SheetContent: ViewModifier {
    @State private var height: CGFloat = 0

    func body(content: Content) -> some View {
        ScrollView {
            content
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16)
                .padding(.top, 24)
                .padding(.bottom, 16)
                .onGeometryChange(for: CGFloat.self) {
                    $0.size.height
                } action: {
                    height = $0
                }
        }
        .scrollBounceBehavior(.basedOnSize)
        .background(Color(.surface).ignoresSafeArea())
        .presentationDetents(height > 0 ? [.height(height + 24), .large] : [.large])
        .presentationDragIndicator(.visible)
    }
}

extension View {
    func sheetContent() -> some View {
        modifier(SheetContent())
    }
}

struct ConfirmationSheet: View {
    let title: String
    let message: String
    var detail: String?
    let confirmTitle: String
    var failed = false
    let confirm: () -> Void
    let cancel: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(title)
                .hailFont(20, weight: .semibold, lineHeight: 1.25)
                .accessibilityAddTraits(.isHeader)
                .padding(.bottom, 4)
            Text(message)
                .hailBody()
                .padding(.bottom, 8)
            if let detail {
                Text(detail)
                    .hailSecondary()
                    .padding(.bottom, 8)
            }
            if failed {
                FailureCallout()
                    .padding(.vertical, 8)
            }
            Button(confirmTitle, action: confirm)
                .buttonStyle(DangerButtonStyle())
                .padding(.top, 16)
            Button(L10n.string("ios.common.cancel"), action: cancel)
                .buttonStyle(SecondaryButtonStyle())
                .padding(.top, 8)
        }
        .sheetContent()
    }
}

struct ProfileAvatar: View {
    let user: WireUser
    var size: CGFloat = 44

    var body: some View {
        let initials = SettingsText.avatarInitials(of: user)
        ZStack {
            if initials.isEmpty {
                IconView(.user, size: size / 2)
            } else {
                Text(initials)
                    .hailFont(17, weight: .semibold, lineHeight: nil)
            }
        }
        .foregroundStyle(Color(.accent))
        .frame(width: size, height: size)
        .background(Color(.accentSoft), in: Circle())
        .avatarPicture(userId: user.id, token: user.avatar)
        .accessibilityHidden(true)
    }
}
