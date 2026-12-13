import HailModel
import SwiftUI

struct CallScreen: View {
    let presenter: CallPresenter
    let state: WireState

    var body: some View {
        VStack(spacing: 0) {
            if state.session.server?.devMode == true {
                DevBanner()
            }
            if presenter.commandFailed {
                CommandFailedBanner()
            }
            phaseContent
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color(.surface).ignoresSafeArea())
    }

    @ViewBuilder
    private var phaseContent: some View {
        switch presenter.phase {
        case .live:
            LiveCallView(presenter: presenter, state: state)
        case .ended:
            if let ended = presenter.tracker.ended {
                EndedCallView(presenter: presenter, ended: ended, state: state)
            }
        case .failed:
            if let failed = presenter.tracker.failed {
                FailedCallView(presenter: presenter, failed: failed, state: state)
            }
        case .hidden, .settling:
            Color.clear
        }
    }
}

struct CommandFailedBanner: View {
    var body: some View {
        Banner(kind: .error, title: L10n.string("ios.error.command_failed.title")) {
            Text(L10n.string("ios.error.command_failed.body"))
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
    }
}

struct CallPresentation: ViewModifier {
    let state: WireState
    @State private var presenter: CallPresenter

    init(state: WireState, presenter: CallPresenter) {
        self.state = state
        _presenter = State(initialValue: presenter)
    }

    func body(content: Content) -> some View {
        VStack(spacing: 0) {
            if presenter.stripShown {
                ReturnToCallStrip(presenter: presenter, state: state)
            }
            content
        }
        .overlay(alignment: .top) {
            VStack(spacing: 0) {
                if let ringing = presenter.lines.ringing {
                    IncomingBar(presenter: presenter, state: state, call: ringing)
                }
                if presenter.commandFailed && !presenter.coverShown {
                    CommandFailedBanner()
                }
            }
        }
        .fullScreenCover(
            isPresented: Binding(
                get: { presenter.coverShown },
                set: { presenter.setCoverShown($0) })
        ) {
            CallScreen(presenter: presenter, state: state)
        }
        .onChange(of: state.calls, initial: true) {
            presenter.observe(calls: state.calls, failure: state.lastCallFailure)
        }
        .onChange(of: state.lastCallFailure) {
            presenter.observe(calls: state.calls, failure: state.lastCallFailure)
        }
    }
}

extension View {
    func callPresentation(state: WireState, model: AppModel) -> some View {
        modifier(
            CallPresentation(state: state, presenter: Self.makePresenter(model: model)))
    }

    private static func makePresenter(model: AppModel) -> CallPresenter {
        let search = CallDirectory.search(store: model.store)
        #if DEBUG
            return CallPresenter(
                actions: model.callActions, search: search,
                options: CallMocks.launchOptions(arguments: ProcessInfo.processInfo.arguments))
        #else
            return CallPresenter(actions: model.callActions, search: search)
        #endif
    }
}
