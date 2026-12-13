import HailModel
import SwiftUI

struct AccountFormView: View {
    let route: AccountFormRoute
    let state: WireState
    @Environment(\.dismiss) private var dismiss
    @Environment(\.settingsActions) private var actions
    @State private var draft: AccountDraft
    @State private var password = ""
    @State private var saving = false
    @State private var saveFailure: AccountSaveFailure?
    @State private var removing = false
    @State private var removalFailed = false
    @FocusState private var focus: String?

    init(route: AccountFormRoute, state: WireState) {
        self.route = route
        self.state = state
        switch route {
        case .add:
            _draft = State(initialValue: AccountDraft())
        case .edit(let account):
            _draft = State(initialValue: AccountDraft(editing: account))
        }
        _password = State(initialValue: SettingsLaunch.preset.formPassword)
        if case .add = route, let prefill = SettingsLaunch.preset.formDraft {
            _draft = State(initialValue: prefill)
        }
    }

    private var organisation: String {
        state.session.server?.name ?? state.session.server?.domain ?? ""
    }

    private var restrictsDomains: Bool { state.manualPolicy == .allowDomains }

    private var issues: [AccountDraftIssue] {
        draft.issues(passwordIsEmpty: password.isEmpty)
    }

    private var addressInvalid: Bool {
        !draft.address.isEmpty && issues.contains(.address)
    }

    private var domainRefused: Bool {
        if case .domainNotAllowed = saveFailure {
            return true
        }
        return false
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    topNote
                    if saveFailure == .invalid {
                        Callout(
                            kind: .error, title: L10n.string("ios.accounts.invalid.title"),
                            message: L10n.string("ios.accounts.invalid.body"))
                    } else if saveFailure == .personalOff {
                        Callout(
                            kind: .error, title: L10n.string("ios.accounts.off.title"),
                            message: L10n.string("ios.accounts.off.body"))
                    } else if saveFailure == .generic {
                        FailureCallout()
                    }
                    labelField
                    addressField
                    authUserField
                    passwordField
                    advancedRow
                    submit
                    if draft.isEditing {
                        removeButton
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                .padding(.bottom, 16)
            }
            .scrollDismissesKeyboard(.interactively)
            .background(Color(.surface).ignoresSafeArea())
            .navigationBarTitleDisplayMode(.inline)
            .navigationTitle(L10n.string("ios.accounts.form.title"))
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L10n.string("ios.common.cancel")) { dismiss() }
                }
            }
            .navigationDestination(for: AccountFormStep.self) { _ in
                AccountAdvancedView(draft: $draft)
            }
        }
        .task {
            if SettingsLaunch.preset.formAutoSubmit {
                await save()
            }
        }
        .dismissesWhenRevoked {
            removing = false
            dismiss()
        }
        .sheet(isPresented: $removing) {
            ConfirmationSheet(
                title: L10n.format("ios.accounts.remove.title", draft.label),
                message: L10n.string("ios.accounts.remove.body"),
                confirmTitle: L10n.string("ios.accounts.remove"),
                failed: removalFailed,
                confirm: { Task { await remove() } },
                cancel: { removing = false })
        }
    }

    @ViewBuilder
    private var topNote: some View {
        if restrictsDomains {
            Callout(
                kind: .info, title: L10n.string("ios.accounts.domains.title"),
                message: organisation.isEmpty
                    ? L10n.string("ios.accounts.domains.body_plain")
                    : L10n.format("ios.accounts.domains.body", organisation))
        } else {
            Callout(
                kind: .warning, title: L10n.string("ios.accounts.rings.title"),
                message: L10n.string("ios.accounts.rings.body"))
        }
    }

    private var labelField: some View {
        VStack(alignment: .leading, spacing: 0) {
            FieldLabel(text: L10n.string("ios.accounts.label"))
            TextField(L10n.string("ios.accounts.label.placeholder"), text: $draft.label)
                .focused($focus, equals: "label")
                .submitLabel(.next)
                .onSubmit { focus = "address" }
                .fieldChrome()
        }
    }

    private var addressField: some View {
        VStack(alignment: .leading, spacing: 0) {
            FieldLabel(text: L10n.string("ios.accounts.sip_address"))
            TextField(L10n.string("ios.accounts.sip_address.placeholder"), text: $draft.address)
                .keyboardType(.emailAddress)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .focused($focus, equals: "address")
                .submitLabel(.next)
                .onSubmit { focus = "authUser" }
                .onChange(of: draft.address) { saveFailure = nil }
                .fieldChrome(invalid: addressInvalid || domainRefused)
                .accessibilityLabel(L10n.string("ios.accounts.sip_address"))
            if case .domainNotAllowed(let domain) = saveFailure {
                FieldError(text: L10n.format("ios.accounts.domains.refused", organisation, domain))
            } else if addressInvalid {
                FieldError(text: L10n.string("ios.accounts.sip_address.invalid"))
            } else {
                Text(L10n.string("ios.accounts.sip_address.hint"))
                    .hailSecondary()
                    .padding(.top, 6)
            }
        }
    }

    private var authUserField: some View {
        VStack(alignment: .leading, spacing: 0) {
            FieldLabel(text: L10n.string("ios.accounts.auth_user"), optional: true)
            TextField(L10n.string("ios.accounts.auth_same"), text: $draft.authUser)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .focused($focus, equals: "authUser")
                .submitLabel(.next)
                .onSubmit { focus = "password" }
                .fieldChrome()
        }
    }

    private var passwordField: some View {
        VStack(alignment: .leading, spacing: 0) {
            SecretInput(
                label: L10n.string("ios.accounts.password"), text: $password,
                focus: $focus, name: "password", submitLabel: .done
            ) {
                focus = nil
            }
            if draft.isEditing && draft.serverChanged && password.isEmpty {
                FieldError(text: L10n.string("ios.accounts.password.again"))
            } else {
                Text(
                    draft.isEditing
                        ? L10n.string("ios.accounts.password.keep")
                        : L10n.string("ios.accounts.password.hint")
                )
                .hailSecondary()
                .padding(.top, 6)
            }
        }
    }

    private var advancedRow: some View {
        NavigationLink(value: AccountFormStep.advanced) {
            VStack(spacing: 0) {
                SettingsDivider()
                HStack(spacing: 8) {
                    Text(L10n.string("ios.accounts.advanced"))
                        .hailFont(16)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    IconView(.chevronRight, size: 16)
                        .foregroundStyle(Color(.text2))
                }
                .frame(minHeight: 48)
                SettingsDivider()
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    private var submit: some View {
        VStack(alignment: .leading, spacing: 8) {
            Button(
                draft.isEditing
                    ? L10n.string("ios.accounts.save") : L10n.string("ios.accounts.add_submit")
            ) {
                Task { await save() }
            }
            .buttonStyle(PrimaryButtonStyle())
            .disabled(!issues.isEmpty || saving || domainRefused)
            if restrictsDomains {
                Text(L10n.string("ios.accounts.rings_note"))
                    .hailSecondary()
            }
        }
        .padding(.top, 8)
    }

    private var removeButton: some View {
        Button(role: .destructive) {
            removalFailed = false
            removing = true
        } label: {
            Text(L10n.string("ios.accounts.remove"))
                .hailFont(15, weight: .semibold)
                .foregroundStyle(Color(.danger))
                .frame(maxWidth: .infinity, minHeight: 44)
        }
        .buttonStyle(.plain)
    }

    private func save() async {
        guard let input = draft.input(password: password) else {
            return
        }
        saving = true
        defer { saving = false }
        do {
            switch route {
            case .add:
                try await actions.createAccount(input)
            case .edit(let account):
                try await actions.updateAccount(id: account.id, input: input)
            }
            password = ""
            dismiss()
        } catch {
            saveFailure = AccountSaveFailure(
                error, policy: state.manualPolicy, domain: draft.domain)
        }
    }

    private func remove() async {
        guard case .edit(let account) = route else {
            return
        }
        do {
            try await actions.deleteAccount(id: account.id)
            password = ""
            removing = false
            dismiss()
        } catch {
            removalFailed = true
        }
    }
}

enum AccountFormStep: Hashable {
    case advanced
}

struct FieldError: View {
    let text: String

    var body: some View {
        HStack(alignment: .top, spacing: 6) {
            IconView(.alert, size: 16)
                .padding(.top, 4)
            Text(text)
                .hailSecondary()
                .foregroundStyle(Color(.danger))
                .fixedSize(horizontal: false, vertical: true)
        }
        .foregroundStyle(Color(.danger))
        .padding(.top, 6)
        .accessibilityElement(children: .combine)
    }
}

struct AccountAdvancedView: View {
    @Binding var draft: AccountDraft

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                VStack(alignment: .leading, spacing: 0) {
                    FieldLabel(text: L10n.string("ios.accounts.port"), optional: true)
                    TextField(L10n.string("ios.accounts.port.placeholder"), text: $draft.port)
                        .keyboardType(.numberPad)
                        .fieldChrome(invalid: !draft.port.isEmpty && draft.parsedPort == nil)
                        .accessibilityLabel(L10n.string("ios.accounts.port"))
                    if !draft.port.isEmpty && draft.parsedPort == nil {
                        FieldError(text: L10n.string("ios.accounts.port.invalid"))
                    } else {
                        Text(L10n.string("ios.accounts.port.hint"))
                            .hailSecondary()
                            .padding(.top, 6)
                    }
                }
                choiceField(
                    label: L10n.string("ios.accounts.transport"), selection: $draft.transport,
                    options: [.auto, .udp, .tcp, .tls], title: transportTitle)
                choiceField(
                    label: L10n.string("ios.accounts.encryption"), selection: $draft.srtp,
                    options: [.off, .optional, .required], title: srtpTitle)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
        }
        .scrollDismissesKeyboard(.interactively)
        .background(Color(.surface).ignoresSafeArea())
        .navigationTitle(L10n.string("ios.accounts.advanced"))
        .navigationBarTitleDisplayMode(.inline)
    }

    private func choiceField<Value: Hashable>(
        label: String, selection: Binding<Value>, options: [Value],
        title: @escaping (Value) -> String
    ) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            FieldLabel(text: label)
            Menu {
                ForEach(options, id: \.self) { option in
                    Button {
                        selection.wrappedValue = option
                    } label: {
                        if option == selection.wrappedValue {
                            Label(title(option), systemImage: "checkmark")
                        } else {
                            Text(title(option))
                        }
                    }
                }
            } label: {
                HStack(spacing: 8) {
                    Text(title(selection.wrappedValue))
                        .multilineTextAlignment(.leading)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    IconView(.chevronDown, size: 16)
                        .foregroundStyle(Color(.text2))
                }
                .foregroundStyle(Color(.text))
                .fieldChrome()
            }
            .accessibilityLabel(label)
            .accessibilityValue(title(selection.wrappedValue))
        }
    }

    private func transportTitle(_ value: WireTransport) -> String {
        switch value {
        case .auto: L10n.string("ios.accounts.transport.auto")
        case .udp: "UDP"
        case .tcp: "TCP"
        case .tls: "TLS"
        case .unknown(let raw): raw
        }
    }

    private func srtpTitle(_ value: WireSrtp) -> String {
        switch value {
        case .off: L10n.string("ios.accounts.encryption.off")
        case .optional: L10n.string("ios.accounts.encryption.optional")
        case .required: L10n.string("ios.accounts.encryption.required")
        case .unknown(let raw): raw
        }
    }
}
