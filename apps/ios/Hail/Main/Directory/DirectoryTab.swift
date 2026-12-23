import HailModel
import SwiftUI

struct DirectoryTab: View {
    let context: MainContext
    let active: Bool
    @State private var model: DirectoryModel
    @State private var contact: ContactPerson?
    @State private var placer = CallPlacer()
    @FocusState private var focused: Bool

    init(context: MainContext, active: Bool) {
        self.context = context
        self.active = active
        _model = State(
            initialValue: DirectoryModel(
                lookup: context.lookup, initialText: DirectoryLaunch.initialText))
    }

    @AppStorage(PreferenceKey.callFromAccountId) private var line: String?
    private var dialAccount: WireAccount? {
        DialAccounts.pick(accounts: context.state.accounts, rememberedId: line)
    }

    var body: some View {
        VStack(spacing: 0) {
            MainHeader(accounts: context.state.accounts, openSettings: context.openSettings)
            LargeTitle(text: L10n.string("ios.tab.directory"))
            searchField
            content
                .contentShape(Rectangle())
                .simultaneousGesture(TapGesture().onEnded { focused = false })
                .scrollDismissesKeyboard(.interactively)
                .keyboardAvoiding()
        }
        .background(Color(.surface))
        .task {
            if !model.text.isEmpty && model.phase == .idle {
                model.textChanged()
            }
        }
        .onChange(of: active) {
            if !active {
                focused = false
            }
        }
        .onChange(of: context.settingsShown) {
            if context.settingsShown {
                focused = false
            }
        }
        .onChange(of: contact) {
            if contact != nil {
                focused = false
            }
        }
        .onChange(of: model.entries) {
            if active, DirectoryLaunch.opensFirstResult, contact == nil,
                let first = model.entries.first
            {
                contact = ContactPerson(directory: first)
            }
        }
        .navigationDestination(item: $contact) { person in
            ContactDetailView(
                context: context, person: person, backTitle: L10n.string("ios.tab.directory"))
        }
        .dialFailedAlert(placer)
    }

    private var searchField: some View {
        HStack(spacing: 8) {
            IconView(.search, size: 20)
                .foregroundStyle(Color(.text2))
            TextField(
                String(), text: $model.text,
                prompt: Text(L10n.string("ios.directory.search.placeholder"))
                    .foregroundStyle(Color(.text2))
            )
            .hailFont(16)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .submitLabel(.search)
            .focused($focused)
            .onChange(of: model.text) { model.textChanged() }
            .onSubmit { model.retry() }
            .accessibilityLabel(L10n.string("ios.directory.search.placeholder"))
            if !model.text.isEmpty {
                Button {
                    model.clear()
                } label: {
                    GlyphView(.close, size: 20)
                        .foregroundStyle(Color(.text2))
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel(L10n.string("ios.directory.clear"))
            }
        }
        .padding(.leading, 12)
        .padding(.trailing, model.text.isEmpty ? 12 : 0)
        .frame(minHeight: 44)
        .background(Color(.surface2), in: RoundedRectangle(cornerRadius: 10))
        .padding(.horizontal, 16)
        .padding(.bottom, 8)
    }

    @ViewBuilder
    private var content: some View {
        switch model.phase {
        case .idle:
            EmptyState(
                icon: .users,
                title: L10n.string("ios.directory.idle.title"),
                message: L10n.string("ios.directory.idle.body"))
        case .searching:
            ProgressView()
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .accessibilityLabel(L10n.string("ios.directory.searching"))
        case .results:
            results
        case .noResults:
            EmptyState(
                icon: .search,
                title: L10n.format("ios.directory.no_results.title", model.query),
                message: L10n.string("ios.directory.no_results.body"),
                actionTitle: L10n.string("ios.directory.no_results.action")
            ) {
                focused = false
                Task { context.select(.keypad) }
            }
        case .rateLimited:
            retryState(
                icon: .clock,
                title: L10n.string("ios.directory.rate_limited.title"),
                message: model.retryCountdown > 0
                    ? L10n.plural("ios.directory.rate_limited.wait", count: model.retryCountdown)
                    : L10n.string("ios.directory.rate_limited.ready"))
        case .unavailable:
            retryState(
                icon: .wifiOff,
                title: L10n.string("ios.directory.offline.title"),
                message: L10n.string("ios.directory.offline.body"))
        case .interrupted:
            retryState(
                icon: .info,
                title: L10n.string("ios.directory.interrupted.title"),
                message: L10n.string("ios.directory.interrupted.body"))
        case .failed:
            retryState(
                icon: .alert,
                title: L10n.string("ios.error.command_failed.title"),
                message: L10n.string("ios.error.command_failed.body"))
        }
    }

    private func retryState(icon: Icon, title: String, message: String) -> some View {
        EmptyState(
            icon: icon, title: title, message: message,
            actionTitle: L10n.string("ios.directory.retry"),
            actionEnabled: model.canRetry
        ) {
            model.retry()
        }
    }

    private var results: some View {
        let lastId = model.entries.last?.id
        return ScrollView {
            LazyVStack(spacing: 0) {
                Text(L10n.plural("ios.directory.found", count: model.entries.count))
                    .hailSecondary()
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 16)
                    .padding(.bottom, 8)
                    .accessibilityAddTraits(.updatesFrequently)
                ForEach(model.entries) { entry in
                    DirectoryRowView(
                        entry: entry, query: model.query,
                        canCall: dialAccount?.status == .registered,
                        open: { contact = ContactPerson(directory: entry) },
                        call: { call(entry) }
                    )
                    .onAppear {
                        if entry.id == lastId {
                            Task { await model.loadMore() }
                        }
                    }
                }
                footer
            }
        }
    }

    @ViewBuilder
    private var footer: some View {
        if model.moreFailed {
            VStack(spacing: 0) {
                Text(L10n.string("ios.directory.more_failed"))
                    .hailSecondary()
                    .multilineTextAlignment(.center)
                Button(L10n.string("ios.directory.retry")) {
                    Task { await model.retryMore() }
                }
                .buttonStyle(LinkButtonStyle())
            }
            .frame(maxWidth: .infinity)
        } else if model.loadingMore {
            ProgressView()
                .frame(maxWidth: .infinity, minHeight: 56)
        }
    }

    private func call(_ entry: WireDirectoryEntry) {
        guard let account = dialAccount, account.status == .registered,
            let target = entry.extensions.first
        else {
            return
        }
        placer.place(using: context.callActions, accountId: account.id, target: target)
    }
}

enum DirectoryLaunch {
    static var initialText: String {
        #if DEBUG
            MockArguments.value(of: "-HailMockSearch") ?? ""
        #else
            ""
        #endif
    }

    static var opensFirstResult: Bool {
        #if DEBUG
            MockArguments.value(of: "-HailMockOpenFirst") != nil
        #else
            false
        #endif
    }
}
