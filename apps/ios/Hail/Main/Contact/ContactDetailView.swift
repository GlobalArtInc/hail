import HailModel
import SwiftUI

struct ContactDetailView: View {
    let context: MainContext
    let person: ContactPerson
    let backTitle: String
    @Environment(\.dismiss) private var dismiss
    @State private var chosenAccountId: String?
    @AppStorage(PreferenceKey.callFromAccountId) private var rememberedAccountId: String?
    @State private var placer = CallPlacer()

    private var accounts: [WireAccount] {
        DialAccounts.candidates(context.state.accounts)
    }

    private var account: WireAccount? {
        DialAccounts.pick(
            accounts: context.state.accounts, chosenId: chosenAccountId,
            preferredId: person.preferredAccountId, rememberedId: rememberedAccountId)
    }

    private var canCall: Bool {
        account?.status == .registered && !placer.dialing
    }

    var body: some View {
        VStack(spacing: 0) {
            backButton
            ScrollView {
                VStack(spacing: 0) {
                    hero
                    if let number = person.numbers.first, person.numbers.count == 1 {
                        Button {
                            dial(number.dialTarget)
                        } label: {
                            Label(
                                L10n.format("ios.contact.call_number", number.value),
                                systemImage: "phone.fill")
                        }.buttonStyle(PrimaryButtonStyle()).disabled(!canCall)
                    }
                    callFrom
                    details.padding(.top, 14)
                    footer
                }
                .padding(.horizontal, 16)
                .padding(.bottom, 24)
            }
        }
        .background(Color(.bg))
        .toolbar(.hidden, for: .navigationBar)
        .edgeSwipeBack()
        .dialFailedAlert(placer)
    }

    private var backButton: some View {
        HStack {
            Button {
                dismiss()
            } label: {
                HStack(spacing: 2) {
                    IconView(.chevronLeft)
                    Text(backTitle)
                        .hailFont(15)
                }
                .foregroundStyle(Color(.accent))
                .padding(.trailing, 8)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .accessibilityLabel(L10n.format("ios.contact.back", backTitle))
            Spacer(minLength: 0)
            FavouriteButton(person: person).padding(.trailing, 8)
        }
        .padding(.leading, 8)
        .frame(minHeight: 44)
    }

    private var hero: some View {
        VStack(spacing: 0) {
            PersonAvatar(
                name: person.name, hasName: person.hasName, diameter: 104, fontSize: 36,
                userId: person.userId, token: person.avatar
            )
            .padding(8).background(Color(.surface), in: Circle())
            Text(person.name)
                .hailTitle()
                .multilineTextAlignment(.center)
                .padding(.top, 12)
                .accessibilityAddTraits(.isHeader)
            if let department = person.department {
                Text(department)
                    .hailBody()
                    .foregroundStyle(Color(.text2))
                    .multilineTextAlignment(.center)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.top, 8)
        .padding(.bottom, 20)
    }

    @ViewBuilder
    private var details: some View {
        if !person.numbers.isEmpty || person.email != nil {
            VStack(spacing: 0) {
                ForEach(Array(person.numbers.enumerated()), id: \.element.id) { index, number in
                    numberRow(number, separated: index > 0)
                }
                if let email = person.email {
                    emailRow(email, separated: !person.numbers.isEmpty)
                }
            }
            .background(Color(.surface), in: RoundedRectangle(cornerRadius: 20))
            .accessibilityElement(children: .contain)
            .accessibilityLabel(L10n.string("ios.contact.details"))
        }
    }

    private func numberRow(_ number: ContactNumber, separated: Bool) -> some View {
        let isExtension = number.kind == .phoneExtension
        let label = L10n.string(isExtension ? "ios.contact.extension" : "ios.contact.number")
        return HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 0) {
                Text(label)
                    .hailSecondary()
                Text(verbatim: number.value)
                    .hailFont(15, design: isExtension ? .monospaced : .default)
                    .textSelection(.enabled)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if person.numbers.count > 1 {
                Button {
                    dial(number.dialTarget)
                } label: {
                    IconView(.phone, size: 20)
                        .foregroundStyle(canCall ? Color(.accent) : Color(.textDisabled))
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .disabled(!canCall)
                .accessibilityLabel(
                    L10n.format(
                        isExtension ? "ios.contact.call_extension" : "ios.contact.call_number",
                        number.value))
            }
        }
        .padding(.leading, 16)
        .padding(.trailing, 4)
        .padding(.vertical, 8)
        .frame(minHeight: 60)
        .overlay(alignment: .top) { separator(separated) }
    }

    private func emailRow(_ email: String, separated: Bool) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(L10n.string("ios.contact.email"))
                .hailSecondary()
            Text(verbatim: email)
                .hailFont(15)
                .textSelection(.enabled)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .frame(minHeight: 60)
        .overlay(alignment: .top) { separator(separated) }
    }

    @ViewBuilder
    private func separator(_ shown: Bool) -> some View {
        if shown {
            Rectangle().fill(Color(.border)).frame(height: 1)
        }
    }

    @ViewBuilder
    private var callFrom: some View {
        if !accounts.isEmpty {
            Menu {
                ForEach(accounts) { item in
                    Button {
                        chosenAccountId = item.id
                        rememberedAccountId = item.id
                    } label: {
                        if item.id == account?.id {
                            Label(item.callFromTitle, systemImage: "checkmark")
                        } else {
                            Text(item.callFromTitle)
                        }
                    }
                }
            } label: {
                HStack(spacing: 12) {
                    Text(L10n.string("ios.contact.call_from"))
                        .hailFont(15)
                        .foregroundStyle(Color(.text))
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Text(account?.callFromTitle ?? L10n.string("ios.contact.choose_account"))
                        .hailSecondary()
                        .multilineTextAlignment(.trailing)
                    IconView(.chevronRight, size: 16)
                        .foregroundStyle(Color(.text2))
                }
                .padding(.leading, 16)
                .padding(.trailing, 12)
                .frame(minHeight: 48)
                .background(Color(.surface), in: RoundedRectangle(cornerRadius: 20))
                .contentShape(Rectangle())
            }
            .padding(.top, 20)
            .accessibilityLabel(L10n.string("ios.contact.call_from"))
            .accessibilityValue(account?.callFromTitle ?? L10n.string("ios.contact.choose_account"))
        }
    }

    @ViewBuilder
    private var footer: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let note = accountNote {
                Text(note)
                    .hailSecondary()
            }
            if person.fromDirectory, let organisation = context.state.session.server?.name,
                !organisation.isEmpty
            {
                Text(L10n.format("ios.contact.source", organisation))
                    .hailSecondary()
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.top, 6)
    }

    private var accountNote: String? {
        guard let account else {
            let unavailable = person.preferredAccountId != nil && !accounts.isEmpty
            return L10n.string(
                unavailable ? "ios.contact.account_unavailable" : "ios.contact.no_account")
        }
        return account.status == .registered
            ? nil : L10n.format("ios.contact.account_not_registered", account.label)
    }

    private func dial(_ target: String) {
        guard let account, canCall else {
            return
        }
        placer.place(using: context.callActions, accountId: account.id, target: target)
    }
}
