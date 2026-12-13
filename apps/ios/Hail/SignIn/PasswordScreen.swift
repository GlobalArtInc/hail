import HailModel
import SwiftUI

struct PasswordScreen: View {
    let signIn: WireSignIn
    @Bindable var model: SignInModel
    @FocusState private var focus: String?

    private var challenge: WireChallenge? { signIn.challenge }
    private var fields: [WireField] { challenge?.fields ?? [] }
    private var domain: String { SignInModel.domain(of: signIn) }

    var body: some View {
        VStack(spacing: 0) {
            backRow
            ScrollingPage(showsFooter: true) {
                VStack(alignment: .leading, spacing: 0) {
                    ServerChip(domain: domain, encrypted: !model.plainHTTP)
                    Text(L10n.format("ios.signin.org", signIn.organisation ?? domain))
                        .hailTitle()
                        .accessibilityAddTraits(.isHeader)
                        .padding(.top, 16)
                        .padding(.bottom, 8)
                    Text(challenge?.message ?? L10n.string("ios.signin.password.reason"))
                        .hailSecondary()
                        .padding(.bottom, 16)
                    feedback
                    VStack(alignment: .leading, spacing: 16) {
                        ForEach(fields.indices, id: \.self) { index in
                            input(fields[index], isLast: index == fields.count - 1)
                        }
                    }
                    Text(L10n.string("ios.signin.password.fields_from_server"))
                        .hailSecondary()
                        .padding(.top, 6)
                    Button(L10n.string("ios.signin.password.submit")) {
                        submit()
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(!model.form.isComplete(for: fields) || signIn.busy)
                    .padding(.top, 20)
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 24)
            }
        }
        .background(Color(.surface))
        .onAppear {
            model.form.align(to: challenge)
            focus = fields.first?.name
        }
        .onDisappear {
            model.form = ChallengeForm()
        }
        .onChange(of: ChallengeForm.key(for: challenge)) {
            model.form.align(to: challenge)
        }
        .onChange(of: challenge?.error) {
            if challenge?.error != nil {
                focus = fields.first(where: { $0.kind == .secret })?.name ?? fields.first?.name
            }
        }
    }

    private var backRow: some View {
        HStack {
            Button {
                model.restart()
            } label: {
                HStack(spacing: 2) {
                    IconView(.chevronLeft)
                    Text(L10n.string("ios.signin.back"))
                        .hailFont(15)
                }
                .foregroundStyle(Color(.accent))
                .frame(minHeight: 44)
                .padding(.trailing, 8)
                .contentShape(Rectangle())
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 8)
    }

    @ViewBuilder
    private var feedback: some View {
        if let error = challenge?.error {
            Banner(kind: .error) {
                Text(verbatim: error.message)
            }
            .padding(.bottom, 16)
        } else if model.actionFailed {
            Banner(kind: .error, title: L10n.string("ios.error.command_failed.title")) {
                Text(L10n.string("ios.error.command_failed.body"))
            }
            .padding(.bottom, 16)
        }
    }

    @ViewBuilder
    private func input(_ field: WireField, isLast: Bool) -> some View {
        let binding = Binding(
            get: { model.form.values[field.name] ?? "" },
            set: { model.form.values[field.name] = $0 })
        switch field.kind {
        case .secret:
            SecretInput(
                label: field.label, optional: !field.required, text: binding,
                contentType: field.name == "password" ? .password : .newPassword,
                focus: $focus, name: field.name,
                submitLabel: isLast ? .go : .next,
                onSubmit: { advance(from: field) })
        case .choice:
            ChoiceInput(field: field, selection: binding)
        case .otp:
            labelled(field) {
                TextField(String(), text: binding)
                    .keyboardType(.numberPad)
                    .textContentType(.oneTimeCode)
                    .focused($focus, equals: field.name)
                    .fieldChrome()
            }
        default:
            labelled(field) {
                TextField(String(), text: binding)
                    .textContentType(field.name == "username" ? .username : nil)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(isLast ? .go : .next)
                    .focused($focus, equals: field.name)
                    .onSubmit { advance(from: field) }
                    .fieldChrome()
                    .accessibilityLabel(field.label)
            }
        }
    }

    private func labelled<Content: View>(
        _ field: WireField, @ViewBuilder content: () -> Content
    ) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            FieldLabel(text: field.label, optional: !field.required)
            content()
        }
    }

    private func advance(from field: WireField) {
        guard let index = fields.firstIndex(where: { $0.name == field.name }) else {
            return
        }
        if index + 1 < fields.count {
            focus = fields[index + 1].name
        } else {
            submit()
        }
    }

    private func submit() {
        guard let challenge else {
            return
        }
        focus = nil
        model.submit(challenge)
    }
}

struct ChoiceInput: View {
    let field: WireField
    @Binding var selection: String

    private var options: [WireChoiceOption] { field.options ?? [] }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            FieldLabel(text: field.label, optional: !field.required)
            if options.count <= 4 {
                VStack(spacing: 0) {
                    ForEach(options.indices, id: \.self) { index in
                        radio(options[index])
                        if index < options.count - 1 {
                            Rectangle().fill(Color(.border)).frame(height: 1)
                        }
                    }
                }
                .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Color(.borderStrong)))
                .clipShape(RoundedRectangle(cornerRadius: 8))
            } else {
                Menu {
                    ForEach(options, id: \.value) { option in
                        Button(option.label) { selection = option.value }
                    }
                } label: {
                    HStack {
                        menuLabel
                        Spacer(minLength: 0)
                        IconView(.chevronDown, size: 16)
                    }
                    .foregroundStyle(Color(.text))
                    .fieldChrome()
                }
            }
        }
    }

    @ViewBuilder
    private var menuLabel: some View {
        if let chosen = options.first(where: { $0.value == selection }) {
            Text(chosen.label)
        } else {
            Text(L10n.string("ios.signin.password.choose"))
                .foregroundStyle(Color(.text2))
        }
    }

    private func radio(_ option: WireChoiceOption) -> some View {
        let selected = selection == option.value
        return Button {
            selection = option.value
        } label: {
            HStack(spacing: 12) {
                Circle()
                    .strokeBorder(selected ? Color(.accent) : Color(.borderStrong), lineWidth: 2)
                    .background(
                        Circle().fill(selected ? Color(.accent) : Color.clear).padding(5)
                    )
                    .frame(width: 20, height: 20)
                Text(option.label)
                    .hailFont(16)
                    .foregroundStyle(Color(.text))
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 12)
            .frame(minHeight: 48)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}
