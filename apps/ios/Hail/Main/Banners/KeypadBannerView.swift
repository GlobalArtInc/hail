import HailModel
import SwiftUI

struct KeypadBannerActions {
    let openAppStore: (() -> Void)?
    let turnOffDoNotDisturb: () -> Void
}

struct KeypadBannerView: View {
    let banner: KeypadBanner
    let actions: KeypadBannerActions

    var body: some View {
        BannerCard(
            kind: kind, icon: icon, title: title, message: message, trailingAction: trailing
        ) {
            switch banner {
            case .microphoneDenied:
                OpenSettingsButton(style: .compact)
            case .updateRequired:
                if let openAppStore = actions.openAppStore {
                    Button(action: openAppStore) {
                        HStack(spacing: 8) {
                            Text(L10n.string("ios.banner.update.action"))
                            GlyphView(.externalLink, size: 20)
                        }
                    }
                    .buttonStyle(CompactSecondaryButtonStyle())
                }
            case .doNotDisturb:
                Button(L10n.string("ios.banner.dnd.turn_off"), action: actions.turnOffDoNotDisturb)
                    .buttonStyle(CompactSecondaryButtonStyle())
            case .offline, .unreachable:
                EmptyView()
            }
        }
    }

    private var trailing: Bool {
        banner == .doNotDisturb
    }

    private var kind: BannerKind {
        banner == .doNotDisturb ? .info : .warning
    }

    private var icon: BannerIcon {
        switch banner {
        case .offline: .system(.wifiOff)
        case .doNotDisturb: .glyph(.bellOff)
        default: .system(.warning)
        }
    }

    private var title: String {
        switch banner {
        case .offline:
            L10n.string("ios.banner.offline.title")
        case .updateRequired(let organisation, let version):
            L10n.format("ios.banner.update.title", organisation, version)
        case .unreachable(let host):
            if let host, !host.isEmpty {
                L10n.format("ios.banner.unreachable.title", host)
            } else {
                L10n.string("ios.banner.unreachable.title_generic")
            }
        case .microphoneDenied:
            L10n.string("ios.banner.mic_denied.title")
        case .doNotDisturb:
            L10n.string("ios.banner.dnd.title")
        }
    }

    private var message: String {
        switch banner {
        case .offline:
            L10n.string("ios.banner.offline.body")
        case .updateRequired(let organisation, _):
            L10n.format("ios.banner.update.body", organisation)
        case .unreachable:
            L10n.string("ios.banner.unreachable.body")
        case .microphoneDenied:
            L10n.string("ios.banner.mic_denied.body")
        case .doNotDisturb:
            L10n.string("ios.banner.dnd.body")
        }
    }
}

enum BannerIcon {
    case system(Icon)
    case glyph(Glyph)
}

struct BannerCard<Action: View>: View {
    let kind: BannerKind
    let icon: BannerIcon
    let title: String
    let message: String
    var trailingAction = false
    @ViewBuilder let action: Action

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            iconView
                .foregroundStyle(kind.tint)
            VStack(alignment: .leading, spacing: 0) {
                Text(title)
                    .hailFont(15, weight: .semibold, lineHeight: 1.45)
                Text(message)
                    .hailFont(14, lineHeight: 1.45)
                if !trailingAction {
                    action.padding(.top, 8)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if trailingAction {
                VStack(spacing: 0) {
                    Spacer(minLength: 0)
                    action
                    Spacer(minLength: 0)
                }
            }
        }
        .padding(12)
        .background(kind.background, in: RoundedRectangle(cornerRadius: 12))
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder
    private var iconView: some View {
        switch icon {
        case .system(let icon): IconView(icon, size: 20)
        case .glyph(let glyph): GlyphView(glyph, size: 20)
        }
    }
}
