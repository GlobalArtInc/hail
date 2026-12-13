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
                StartupView(failure: store.failure)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(background(store.state).ignoresSafeArea())
        .onChange(of: store.state?.signIn.step) {
            if store.state?.signIn.step != .provisioning {
                model.setupDismissed = false
            }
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
            StartupView(failure: .code(.failed))
        } else {
            switch route(state) {
            case .signIn, .setup:
                SignInView(state: state, model: model.signIn) {
                    model.setupDismissed = true
                }
            case .main:
                MainTabView(
                    state: state, callActions: model.callActions, initialTab: model.initialTab,
                    opensSettings: model.opensSettings,
                    signOut: model.signOut)
            }
        }
    }

    private func route(_ state: WireState) -> Route {
        if state.session.kind == .noSession {
            return .signIn
        }
        if state.signIn.step == .provisioning && !model.setupDismissed {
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

    var body: some View {
        if let failure {
            EmptyState(
                icon: .alert, tint: Color(.danger), soft: Color(.dangerSoft),
                title: L10n.string("ios.core.failed.title"),
                message: L10n.string("ios.core.failed.body"),
                note: L10n.format("ios.core.failed.code", failure.logCode))
        } else {
            ProgressView()
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

struct PlaceholderView: View {
    var body: some View {
        EmptyState(
            icon: .info,
            title: L10n.string("ios.placeholder.title"),
            message: L10n.string("ios.placeholder.body")
        )
        .background(Color(.surface).ignoresSafeArea())
    }
}
