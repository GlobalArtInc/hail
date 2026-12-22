import HailModel
import SwiftUI

struct RootView: View {
    let model: AppModel

    private enum Route {
        case signIn
        case setup
        case main
    }

    var body: some View {
        let store = model.store
        VStack(spacing: 0) {
            if let state = store.state {
                banners(state)
                content(state)
            } else {
                StartupView(failure: store.failure, lines: model.coreLog.lines)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(background(store.state).ignoresSafeArea())
        .environment(\.audioRoutes, model.audioRoutes)
        .environment(\.diagnostics, model.diagnostics)
        .environment(\.keyTones, model.keyTones)
        .environment(\.avatars, model.avatars)
        .environment(\.settingsActions, model.settingsActions)
        .onChange(of: store.state, initial: true) {
            model.observe(store.state)
        }
    }

    @ViewBuilder
    private func banners(_ state: WireState) -> some View {
        if state.session.server?.devMode == true {
            DevBanner()
        }
        if state.secretStore.backend == .ephemeral {
            SecretStoreBanner()
        }
    }

    @ViewBuilder
    private func content(_ state: WireState) -> some View {
        if state.core.status == .failed {
            StartupView(failure: .code(.failed), lines: model.coreLog.lines)
        } else {
            switch route(state) {
            case .signIn:
                SignInView(state: state, model: model.signIn)
            case .setup:
                SetupScreen(
                    state: state, encrypted: !model.signIn.plainHTTP,
                    showsContinue: model.setup.continueAvailable, finish: model.continueSetup)
            case .main:
                MainTabView(
                    state: state, store: model.store, callActions: model.callActions,
                    lookup: StoreLookup(store: model.store), initialTab: model.initialTab,
                    opensSettings: model.opensSettings,
                    signOut: model.signOut
                )
                .callPresentation(state: state, model: model)
            }
        }
    }

    private func route(_ state: WireState) -> Route {
        if state.session.kind == .noSession {
            return state.signIn.step == .provisioning ? .setup : .signIn
        }
        if model.setup.observing(state).isActive {
            return .setup
        }
        return .main
    }

    private func background(_ state: WireState?) -> Color {
        guard let state else {
            return Color(.surface)
        }
        return route(state) == .setup ? Color(.bg) : Color(.surface)
    }
}

struct StartupView: View {
    let failure: CoreFailure?
    var lines: [String] = []

    var body: some View {
        if let failure {
            failed(failure)
        } else {
            ProgressView()
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    @ViewBuilder
    private func failed(_ failure: CoreFailure) -> some View {
        let summary = EmptyState(
            icon: .alert, tint: Color(.danger), soft: Color(.dangerSoft),
            title: L10n.string("ios.core.failed.title"),
            message: L10n.string("ios.core.failed.body"),
            note: L10n.format("ios.core.failed.code", failure.logCode))
        if lines.isEmpty {
            summary
        } else {
            GeometryReader { proxy in
                ScrollView {
                    VStack(spacing: 0) {
                        summary
                        CoreLogDetails(lines: lines)
                    }
                    .frame(minHeight: proxy.size.height)
                }
                .scrollBounceBehavior(.basedOnSize)
            }
        }
    }
}

private struct CoreLogDetails: View {
    let lines: [String]

    private static let linesHeight: CGFloat = 200

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            DisclosureGroup(L10n.string("ios.core.failed.details")) {
                ScrollView {
                    Text(lines.joined(separator: "\n"))
                        .font(.caption.monospaced())
                        .foregroundStyle(Color(.text2))
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: Self.linesHeight)
                .padding(.top, 8)
            }
            ShareLink(L10n.string("ios.core.failed.share"), item: report)
        }
        .padding(.horizontal, 32)
        .padding(.bottom, 24)
    }

    private var report: String {
        ([Self.versionLine, Self.noticeLine] + lines).joined(separator: "\n")
    }

    private static let noticeLine =
        "These lines can contain server names, user names and file paths. Review them before posting."

    private static var versionLine: String {
        let info = Bundle.main.infoDictionary
        let version = info?["CFBundleShortVersionString"] as? String ?? "unknown"
        let build = info?["CFBundleVersion"] as? String ?? "unknown"
        return "Hail \(version) (\(build))"
    }
}
