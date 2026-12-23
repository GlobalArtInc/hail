import HailModel
import SwiftUI

struct KeypadTab: View {
    let context: MainContext
    let active: Bool
    @Environment(MicrophonePermissionModel.self) private var microphone
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.openURL) private var openURL
    @Environment(\.keyTones) private var keyTones
    @State private var input = KeypadInput()
    @AppStorage(PreferenceKey.callFromAccountId) private var rememberedAccountId: String?
    @State private var actionFailed = false
    @State private var dialing = false
    @State private var showsCallFrom = false
    @State private var historyStale = false
    @State private var loader: KeypadSuggestionLoader

    init(context: MainContext, active: Bool) {
        self.context = context
        self.active = active
        var input = KeypadInput()
        input.replace(with: KeypadLaunch.digits)
        _input = State(initialValue: input)
        _showsCallFrom = State(initialValue: KeypadLaunch.opensCallFrom && active)
        _loader = State(initialValue: KeypadSuggestionLoader(store: context.store))
    }

    private var accounts: [WireAccount] {
        DialAccounts.candidates(context.state.accounts)
    }

    private var account: WireAccount? {
        DialAccounts.pick(accounts: context.state.accounts, chosenId: rememberedAccountId)
    }

    private var banner: KeypadBanner? {
        KeypadBanner.current(state: context.state, microphone: microphone.access)
    }

    private var shownBanner: KeypadBanner? {
        guard let banner, input.isEmpty || banner == .offline else {
            return nil
        }
        return banner
    }

    private var readiness: CallReadiness {
        CallReadiness(input: input, account: account)
    }

    var body: some View {
        VStack(spacing: 0) {
            MainHeader(
                accounts: context.state.accounts,
                updateRequired: KeypadBanner.updateRequired(context.state) != nil,
                chooseLine: { showsCallFrom = true }, openSettings: context.openSettings)
            if accounts.isEmpty {
                noAccounts
            } else {
                keypad
            }
        }
        .background(Color(.surface))
        .sheet(isPresented: $showsCallFrom) {
            CallFromSheet(
                accounts: accounts, selectedId: account?.id,
                choose: {
                    rememberedAccountId = $0
                    showsCallFrom = false
                })
        }
        .onChange(of: input.digits, initial: true) {
            actionFailed = false
            loader.refresh(digits: input.digits)
        }
        .onChange(of: context.state.history.rev) {
            if active {
                loader.refresh(digits: input.digits)
            } else {
                historyStale = true
            }
        }
        .onChange(of: active) {
            guard active else {
                return
            }
            if historyStale {
                historyStale = false
                loader.refresh(digits: input.digits)
            } else {
                loader.resume(digits: input.digits)
            }
        }
        .onAppear {
            if active {
                loader.resume(digits: input.digits)
            }
        }
        .onDisappear { loader.cancel() }
    }

    private var noAccounts: some View {
        let organisation = context.state.session.server?.name ?? ""
        return EmptyState(
            icon: .user,
            title: L10n.string("ios.keypad.no_accounts.title"),
            message: organisation.isEmpty
                ? L10n.string("ios.keypad.no_accounts.body_personal")
                : L10n.format("ios.keypad.no_accounts.body", organisation),
            actionTitle: L10n.string("ios.keypad.no_accounts.add"),
            note: L10n.string("ios.keypad.no_accounts.note"))
    }

    @ViewBuilder
    private var keypad: some View {
        if typeSize.isAccessibilitySize {
            ScrollView {
                column(metrics: nil)
            }
            .scrollBounceBehavior(.basedOnSize)
        } else {
            GeometryReader { proxy in
                let metrics = KeypadMetrics(
                    availableHeight: proxy.size.height,
                    preferredRegion: shownBanner?.regionHeight ?? KeypadMetrics.regionHeight)
                if shownBanner != nil && !metrics.regionFits
                    && metrics.keySide < KeypadMetrics.tallKeySide
                {
                    ScrollView {
                        column(metrics: nil)
                    }
                    .scrollBounceBehavior(.basedOnSize)
                } else {
                    column(metrics: metrics)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                }
            }
        }
    }

    private func column(metrics: KeypadMetrics?) -> some View {
        VStack(spacing: 0) {
            Spacer(minLength: 0).frame(maxHeight: 44)
            numberDisplay
            region(height: metrics?.regionHeight)
            keyGrid(side: metrics?.keySide ?? 72, gap: metrics?.keyGap ?? 10)
            callActions(side: metrics?.keySide ?? 72)
        }
    }

    private var numberDisplay: some View {
        HStack(spacing: 0) {
            Group {
                if input.isEmpty {
                    Text(L10n.string("ios.keypad.placeholder"))
                        .foregroundStyle(Color(.text2))
                } else {
                    Text(input.digits)
                        .foregroundStyle(Color(.text))
                        .monospacedDigit()
                }
            }
            .font(.system(size: input.isEmpty ? 28 : 38, weight: .medium))
            .lineLimit(1)
            .minimumScaleFactor(0.5)
            .frame(maxWidth: .infinity)
            .accessibilityLabel(L10n.string("ios.keypad.number"))
            .accessibilityValue(input.digits)
        }
        .frame(minHeight: 56)
        .padding(.horizontal, 16)
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
    }

    @ViewBuilder
    private func region(height: Double?) -> some View {
        let content = KeypadRegion(
            banner: shownBanner, rows: visibleRows, maxRows: height.map(rowCapacity),
            loaded: loader.loadedDigits == input.digits,
            digits: input.digits, readinessNote: readinessNote, failed: actionFailed,
            choose: choose, bannerActions: bannerActions)
        if let height {
            ScrollView {
                content
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(height: height, alignment: .top)
        } else {
            content
                .frame(minHeight: KeypadMetrics.regionHeight, alignment: .top)
        }
    }

    private func rowCapacity(for height: Double) -> Int {
        max(1, Int((height - 24) / 52))
    }

    private var visibleRows: [KeypadSuggestion] {
        loader.loadedDigits == input.digits ? loader.rows : []
    }

    private var readinessNote: String? {
        switch readiness {
        case .accountRegistering(let label):
            L10n.format("ios.keypad.account_pending", label)
        case .accountUnavailable:
            account?.registrationFailure.map { L10n.string(RegistrationFailureText.labelKey($0)) }
                ?? L10n.string("ios.keypad.account_unavailable")
        default:
            nil
        }
    }

    private var bannerActions: KeypadBannerActions {
        KeypadBannerActions(
            openAppStore: AppStoreLink.url.map { url in { openURL(url) } },
            turnOffDoNotDisturb: turnOffDoNotDisturb)
    }

    private func keyGrid(side: Double, gap: Double) -> some View {
        Grid(horizontalSpacing: 28, verticalSpacing: gap) {
            ForEach(0..<4, id: \.self) { row in
                GridRow {
                    ForEach(KeypadKey.all[(row * 3)..<(row * 3 + 3)]) { key in
                        KeyButton(key: key, side: side) {
                            input.append(key.digit)
                        } onAlternate: {
                            if let alternate = key.altSymbol {
                                input.appendAlternate(alternate, fallback: key.digit)
                            }
                        }
                    }
                }
            }
        }
        .padding(.top, 8)
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .environment(\.keyTones, gridTones)
    }

    private var gridTones: any KeyTones {
        dialing ? SilentKeyTones() : keyTones
    }

    private func callActions(side: Double) -> some View {
        let international = "+" + input.digits
        return HStack(spacing: 28) {
            Button {
                input.replace(with: international)
            } label: {
                Image(systemName: "plus").font(.system(size: 23, weight: .medium))
                    .frame(width: side, height: side).contentShape(Rectangle())
            }
            .disabled(!DialTarget.accepts(international))
            .accessibilityLabel(Text(verbatim: "+"))
            Button {
                dial(to: input.digits)
            } label: {
                Image(systemName: "phone.fill")
                    .font(.system(size: min(side, 68) * 0.42))
                    .foregroundStyle(readiness.canCall ? Color.white : Color(.textDisabled))
                    .frame(width: min(side, 68), height: min(side, 68))
                    .background(
                        readiness.canCall ? Color(.accentSolid) : Color(.surface2), in: Circle()
                    )
                    .shadow(
                        color: Color(.accentSolid).opacity(readiness.canCall ? 0.25 : 0), radius: 9,
                        y: 4
                    )
                    .frame(width: side, height: side)
            }
            .disabled(!readiness.canCall || dialing)
            .accessibilityLabel(L10n.string("ios.keypad.call"))
            Button {
                input.deleteLast()
            } label: {
                IconView(.backspace, size: 26)
                    .frame(width: side, height: side).contentShape(Rectangle())
            }
            .disabled(input.isEmpty)
            .accessibilityLabel(L10n.string("ios.keypad.delete"))
            .simultaneousGesture(
                LongPressGesture(minimumDuration: 0.5).onEnded { _ in input.clear() })
        }
        .buttonStyle(.plain)
        .frame(maxWidth: .infinity, minHeight: 84)
    }

    private func choose(_ suggestion: KeypadSuggestion) {
        dial(to: suggestion.target, ready: account?.status == .registered)
    }

    private func dial(to target: String, ready: Bool? = nil) {
        guard !dialing else {
            return
        }
        guard let account, ready ?? readiness.canCall else {
            input.replace(with: PeerLabel(peer: target).dialTarget)
            return
        }
        dialing = true
        actionFailed = false
        Task {
            do {
                try await context.callActions.dial(accountId: account.id, target: target)
            } catch {
                actionFailed = true
            }
            dialing = false
        }
    }

    private func turnOffDoNotDisturb() {
        actionFailed = false
        Task {
            do {
                _ = try await context.store.execute(.callSetDnd(enabled: false))
            } catch {
                actionFailed = true
            }
        }
    }
}
