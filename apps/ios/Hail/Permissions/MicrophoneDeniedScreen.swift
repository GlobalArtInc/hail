import SwiftUI

struct MicrophoneDeniedScreen: View {
    let model: MicrophonePermissionModel

    var body: some View {
        PermissionPage(background: Color(.bg)) {
            VStack(alignment: .leading, spacing: 0) {
                Text(L10n.string("ios.perm.denied.title"))
                    .hailTitle()
                    .accessibilityAddTraits(.isHeader)
                    .padding(.bottom, 8)
                Text(L10n.string("ios.perm.denied.body"))
                    .hailBody()
                    .padding(.bottom, 20)
                row
                Text(L10n.string("ios.perm.denied.note"))
                    .hailSecondary()
                    .padding(.top, 8)
                    .padding(.horizontal, 16)
                Spacer(minLength: 24)
                OpenSettingsButton(style: .primary)
                Button(L10n.string("ios.signin.continue")) {
                    model.continueAfterDenied()
                }
                .buttonStyle(SecondaryButtonStyle())
                .padding(.top, 12)
            }
            .padding(.horizontal, 16)
            .padding(.top, 24)
        }
    }

    private var row: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) {
                rowTitle
                notAllowed
            }
            VStack(alignment: .leading, spacing: 8) {
                rowTitle
                notAllowed
            }
            .padding(.vertical, 12)
        }
        .padding(.horizontal, 16)
        .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
        .background(Color(.surface), in: RoundedRectangle(cornerRadius: 12))
        .accessibilityElement(children: .combine)
    }

    private var rowTitle: some View {
        HStack(spacing: 12) {
            GlyphView(.micOff, size: 20)
                .foregroundStyle(Color(.accent))
            Text(L10n.string("ios.perm.microphone"))
                .hailBody()
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private var notAllowed: some View {
        HStack(spacing: 4) {
            IconView(.alert, size: 14)
            Text(L10n.string("ios.perm.not_allowed"))
                .hailFont(14, weight: .semibold)
                .fixedSize(horizontal: true, vertical: false)
        }
        .foregroundStyle(Color(.danger))
        .padding(.horizontal, 8)
        .frame(minHeight: 24)
        .background(Color(.dangerSoft), in: Capsule())
    }
}

struct OpenSettingsButton: View {
    enum Style {
        case primary
        case compact
    }

    let style: Style
    @Environment(\.openURL) private var openURL

    var body: some View {
        switch style {
        case .primary:
            Button(action: open) { label }
                .buttonStyle(PrimaryButtonStyle())
        case .compact:
            Button(action: open) { label }
                .buttonStyle(CompactSecondaryButtonStyle())
        }
    }

    private var label: some View {
        HStack(spacing: 8) {
            Text(L10n.string("ios.perm.open_settings"))
            GlyphView(.externalLink, size: 20)
        }
    }

    private func open() {
        if let url = URL(string: UIApplication.openSettingsURLString) {
            openURL(url)
        }
    }
}
