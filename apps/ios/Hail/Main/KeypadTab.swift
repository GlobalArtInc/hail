import HailModel
import SwiftUI

struct KeypadTab: View {
    let context: MainContext
    @State private var input = KeypadInput()
    @State private var chosenAccountId: String?
    @State private var dialFailed = false
    @State private var dialing = false

    private var accounts: [WireAccount] {
        context.state.accounts.filter { $0.status != .offByPolicy }
    }

    private var account: WireAccount? {
        if let chosenAccountId, let match = accounts.first(where: { $0.id == chosenAccountId }) {
            return match
        }
        return accounts.first(where: { $0.status == .registered }) ?? accounts.first
    }

    var body: some View {
        VStack(spacing: 0) {
            MainHeader(accounts: context.state.accounts, openSettings: context.openSettings)
            if accounts.isEmpty {
                noAccounts
            } else {
                keypad
            }
        }
        .background(Color(.surface))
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

    private var keypad: some View {
        VStack(spacing: 0) {
            callFromRow
            numberDisplay
            suggestions
            keyGrid
            callButton
        }
    }

    private var callFromRow: some View {
        Menu {
            ForEach(accounts) { item in
                Button {
                    chosenAccountId = item.id
                } label: {
                    if item.id == account?.id {
                        Label(item.callFromTitle, systemImage: "checkmark")
                    } else {
                        Text(item.callFromTitle)
                    }
                }
            }
        } label: {
            HStack(spacing: 6) {
                Text(L10n.string("ios.keypad.call_from"))
                    .foregroundStyle(Color(.text2))
                Text(account?.callFromTitle ?? "")
                    .fontWeight(.semibold)
                    .foregroundStyle(Color(.accent))
                    .lineLimit(1)
                IconView(.chevronDown, size: 16)
                    .foregroundStyle(Color(.accent))
            }
            .hailFont(14)
            .padding(.horizontal, 12)
            .frame(minHeight: 44)
        }
        .accessibilityLabel(L10n.string("ios.keypad.call_from"))
        .accessibilityValue(account?.callFromTitle ?? "")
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
            .font(.system(size: 34, weight: .medium))
            .lineLimit(1)
            .minimumScaleFactor(0.5)
            .frame(maxWidth: .infinity)
            .accessibilityLabel(L10n.string("ios.keypad.number"))
            .accessibilityValue(input.digits)
            if input.isEmpty {
                Color.clear.frame(width: 44, height: 44)
            } else {
                Button {
                    input.deleteLast()
                } label: {
                    IconView(.backspace)
                        .foregroundStyle(Color(.text2))
                        .frame(width: 44, height: 44)
                }
                .accessibilityLabel(L10n.string("ios.keypad.delete"))
                .simultaneousGesture(
                    LongPressGesture(minimumDuration: 0.5).onEnded { _ in input.clear() })
            }
        }
        .frame(minHeight: 56)
        .padding(.leading, 52)
        .padding(.trailing, 8)
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
    }

    private var suggestions: some View {
        VStack(alignment: .leading, spacing: 0) {
            if dialFailed {
                Banner(kind: .error, title: L10n.string("ios.error.command_failed.title")) {
                    Text(L10n.string("ios.error.command_failed.body"))
                }
            } else if let note = readinessNote {
                Text(note)
                    .hailSecondary()
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 16)
        .frame(maxWidth: .infinity, minHeight: 0, maxHeight: 132, alignment: .topLeading)
        .layoutPriority(1)
    }

    private var readiness: CallReadiness {
        CallReadiness(input: input, account: account)
    }

    private var readinessNote: String? {
        switch readiness {
        case .accountRegistering(let label):
            L10n.format("ios.keypad.account_pending", label)
        case .accountUnavailable:
            L10n.string("ios.keypad.account_unavailable")
        default:
            nil
        }
    }

    private var keyGrid: some View {
        Grid(horizontalSpacing: 28, verticalSpacing: 10) {
            ForEach(0..<4, id: \.self) { row in
                GridRow {
                    ForEach(KeypadKey.all[(row * 3)..<(row * 3 + 3)]) { key in
                        KeyButton(key: key) {
                            input.append(key.digit)
                        } onAlternate: {
                            if let alternate = key.altSymbol {
                                input.append(alternate)
                            }
                        }
                    }
                }
            }
        }
        .padding(.top, 8)
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
    }

    private var callButton: some View {
        VStack {
            Spacer(minLength: 0)
            Button {
                dial()
            } label: {
                IconView(.phone, size: 28)
                    .foregroundStyle(readiness.canCall ? Color.white : Color(.textDisabled))
                    .frame(width: 64, height: 64)
                    .background(
                        readiness.canCall ? Color(.successSolid) : Color(.surface2), in: Circle())
            }
            .disabled(!readiness.canCall || dialing)
            .accessibilityLabel(L10n.string("ios.keypad.call"))
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, minHeight: 84)
        .onChange(of: input) { dialFailed = false }
    }

    private func dial() {
        guard let account, readiness.canCall else {
            return
        }
        dialing = true
        dialFailed = false
        let target = input.digits
        Task {
            do {
                try await context.callActions.dial(accountId: account.id, target: target)
            } catch {
                dialFailed = true
            }
            dialing = false
        }
    }
}

struct KeyButton: View {
    let key: KeypadKey
    let onTap: () -> Void
    let onAlternate: () -> Void

    var body: some View {
        gestures
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(key.digit)
            .accessibilityAddTraits(.isButton)
            .accessibilityAction(.default, onTap)
    }

    @ViewBuilder
    private var gestures: some View {
        if key.altSymbol == nil {
            face.onTapGesture(perform: onTap)
        } else {
            face
                .onTapGesture(perform: onTap)
                .onLongPressGesture(minimumDuration: 0.4, perform: onAlternate)
        }
    }

    private var face: some View {
        VStack(spacing: 0) {
            Text(key.digit)
                .font(.system(size: 28))
                .foregroundStyle(Color(.text))
            Text(key.letters)
                .font(.system(size: 14))
                .foregroundStyle(Color(.text2))
                .frame(minHeight: 16)
        }
        .frame(width: 72, height: 72)
        .background(Color(.surface2), in: Circle())
        .contentShape(Circle())
    }
}
