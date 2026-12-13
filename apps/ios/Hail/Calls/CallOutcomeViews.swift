import HailModel
import SwiftUI

struct EndedCallView: View {
    let presenter: CallPresenter
    let ended: EndedCall
    let state: WireState

    private var account: String? {
        state.accounts.first { $0.id == ended.accountId }?.label
    }

    var body: some View {
        CallScrollPage { bottom in
            VStack(spacing: 0) {
                CallOutcomeHeader(line: ended.line, account: account)
                Spacer(minLength: 16)
                VStack(spacing: 0) {
                    CallAvatar(initials: ended.party.initials, size: 88)
                    Text(ended.party.title)
                        .hailFont(28, weight: .semibold, lineHeight: 1.25)
                        .multilineTextAlignment(.center)
                        .padding(.top, 12)
                    Text(
                        L10n.string(
                            ended.transferred
                                ? "ios.calls.ended.transferred" : "ios.calls.ended.title")
                    )
                    .hailFont(20, weight: .semibold, lineHeight: 1.25)
                    .padding(.top, 8)
                    .accessibilityAddTraits(.isHeader)
                    if let seconds = ended.seconds {
                        Text(CallClock.duration(seconds))
                            .hailFont(17)
                            .monospacedDigit()
                            .padding(.top, 4)
                    }
                    if let account {
                        Text(L10n.format("ios.calls.via_only", account))
                            .hailBody()
                            .foregroundStyle(Color(.text2))
                            .padding(.top, 2)
                    }
                }
                .padding(.horizontal, 24)
                Spacer(minLength: 16)
                Text(L10n.string("ios.calls.ended.returns"))
                    .hailSecondary()
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 24)
                    .padding(.bottom, 12)
                RoundCallButton(
                    symbol: .icon(.phone), title: L10n.string("ios.calls.call_again"),
                    fill: Color(.successSolid)
                ) {
                    presenter.callAgain(accountId: ended.accountId, target: ended.peer)
                }
                Button(L10n.string("ios.calls.done")) {
                    presenter.dismissEnded()
                }
                .buttonStyle(SecondaryButtonStyle())
                .padding(.horizontal, 24)
                .padding(.top, 12)
                .padding(.bottom, bottom)
            }
        }
    }
}

struct FailedCallView: View {
    let presenter: CallPresenter
    let failed: FailedCall
    let state: WireState

    private var account: String? {
        state.accounts.first { $0.id == failed.accountId }?.label
    }

    var body: some View {
        CallScrollPage { bottom in
            VStack(spacing: 0) {
                CallOutcomeHeader(line: failed.line, account: account)
                Spacer(minLength: 16)
                VStack(spacing: 0) {
                    IconView(.alert)
                        .foregroundStyle(Color(.danger))
                        .frame(width: 56, height: 56)
                        .background(Color(.dangerSoft), in: Circle())
                    Text(L10n.string("ios.calls.failed.title"))
                        .hailFont(20, weight: .semibold, lineHeight: 1.25)
                        .multilineTextAlignment(.center)
                        .padding(.top, 12)
                        .accessibilityAddTraits(.isHeader)
                    Text(failed.party.title)
                        .hailFont(28, lineHeight: 1.25)
                        .monospacedDigit()
                        .multilineTextAlignment(.center)
                        .padding(.top, 8)
                    Text(reason)
                        .hailFont(17)
                        .multilineTextAlignment(.center)
                        .padding(.top, 4)
                    if let detail {
                        Text(detail)
                            .hailSecondary()
                            .multilineTextAlignment(.center)
                            .padding(.top, 2)
                    }
                }
                .padding(.horizontal, 24)
                .accessibilityElement(children: .combine)
                Spacer(minLength: 16)
                RoundCallButton(
                    symbol: .icon(.phone), title: L10n.string("ios.calls.call_again"),
                    fill: Color(.successSolid)
                ) {
                    presenter.callAgain(accountId: failed.accountId, target: failed.peer)
                }
                Button(L10n.string("ios.calls.close")) {
                    presenter.dismissFailed()
                }
                .buttonStyle(SecondaryButtonStyle())
                .padding(.horizontal, 24)
                .padding(.top, 12)
                .padding(.bottom, bottom)
            }
        }
    }

    private var reason: String {
        guard let status = failed.text.status else {
            return L10n.string(failed.text.key)
        }
        return L10n.format(failed.text.key, String(status))
    }

    private var detail: String? {
        var parts: [String] = []
        if let status = failed.status {
            parts.append(L10n.format("ios.calls.failed.sip", String(status)))
        }
        if let account {
            parts.append(L10n.format("ios.calls.via_only", account))
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }
}

struct CallOutcomeHeader: View {
    let line: Int?
    let account: String?

    var body: some View {
        Text(title)
            .hailSecondary()
            .frame(maxWidth: .infinity, minHeight: 44)
            .accessibilityAddTraits(.isHeader)
    }

    private var title: String {
        switch (line, account) {
        case (let line?, let account?): L10n.format("ios.calls.line", String(line), account)
        case (let line?, nil): L10n.format("ios.calls.line_only", String(line))
        case (nil, let account?): account
        case (nil, nil): ""
        }
    }
}
