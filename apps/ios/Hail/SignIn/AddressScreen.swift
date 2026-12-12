import HailModel
import SwiftUI

struct AddressScreen: View {
    enum Mode {
        case idle
        case resolving
        case notFound
        case offline
    }

    let signIn: WireSignIn
    let mode: Mode
    @Bindable var model: SignInModel
    @FocusState private var focused: Bool

    private var domain: String { SignInModel.domain(of: signIn) }
    private var resolving: Bool { mode == .resolving }
    private var locked: Bool { resolving || signIn.busy }
    private var invalid: Bool { mode == .notFound || mode == .offline }

    var body: some View {
        VStack(spacing: 0) {
            ScrollingPage(showsFooter: true) {
                VStack(alignment: .leading, spacing: 0) {
                    AppLogo()
                    Text(L10n.string("ios.signin.title"))
                        .hailTitle()
                        .accessibilityAddTraits(.isHeader)
                        .padding(.top, resolving ? 12 : 24)
                        .padding(.bottom, 8)
                    Text(L10n.string("ios.signin.subtitle"))
                        .hailBody()
                        .foregroundStyle(Color(.text2))
                        .padding(.bottom, resolving ? 20 : 28)
                    FieldLabel(text: L10n.string("ios.signin.address"))
                    field
                    if resolving {
                        resolvingStatus
                    } else {
                        feedback
                    }
                    actions
                    Spacer(minLength: 16)
                    skipSection
                }
                .padding(.horizontal, 24)
                .padding(.top, resolving ? 12 : 40)
            }
        }
        .background(Color(.surface))
        .onAppear {
            model.adopt(signIn)
        }
    }

    private var field: some View {
        TextField(
            String(), text: $model.address,
            prompt: Text(L10n.string("ios.signin.address.placeholder"))
                .foregroundStyle(Color(.text2))
        )
        .keyboardType(.emailAddress)
        .textContentType(.username)
        .textInputAutocapitalization(.never)
        .autocorrectionDisabled()
        .submitLabel(.go)
        .focused($focused)
        .disabled(locked)
        .onSubmit { model.discover() }
        .fieldChrome(invalid: invalid, locked: locked)
        .accessibilityLabel(L10n.string("ios.signin.address"))
    }

    private var resolvingStatus: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                IconView(.clock, size: 20)
                    .foregroundStyle(Color(.accent))
                Text(L10n.format("ios.signin.resolving.title", domain))
                    .hailBody()
            }
            .padding(.top, 8)
            .accessibilityElement(children: .combine)
            Button(L10n.string("ios.signin.cancel")) {
                model.cancel()
            }
            .buttonStyle(SecondaryButtonStyle())
            .padding(.top, 12)
            MonospacedText(
                text: L10n.format(
                    "ios.signin.resolving.detail", "https://\(domain)/.well-known/hail",
                    "_hail._tcp.\(domain)"),
                segments: ["https://\(domain)/.well-known/hail", "_hail._tcp.\(domain)"]
            )
            .hailSecondary()
            .padding(.top, 8)
        }
    }

    @ViewBuilder
    private var feedback: some View {
        switch mode {
        case .notFound:
            Banner(kind: .error, title: L10n.format("ios.signin.notfound.title", domain)) {
                MonospacedText(
                    text: L10n.format(
                        "ios.signin.notfound.detail", "\(domain)/.well-known/hail",
                        "_hail._tcp.\(domain)"),
                    segments: ["\(domain)/.well-known/hail", "_hail._tcp.\(domain)"])
            }
            .padding(.top, 12)
        case .offline:
            Banner(kind: .error, title: L10n.string("ios.header.offline")) {
                Text(L10n.string("ios.signin.notfound.offline"))
            }
            .padding(.top, 12)
        default:
            if model.actionFailed {
                Banner(kind: .error, title: L10n.string("ios.error.command_failed.title")) {
                    Text(L10n.string("ios.error.command_failed.body"))
                }
                .padding(.top, 12)
            } else {
                Text(L10n.string("ios.signin.address.hint"))
                    .hailSecondary()
                    .padding(.top, 6)
            }
        }
    }

    @ViewBuilder
    private var actions: some View {
        if !resolving {
            Button(L10n.string("ios.signin.continue")) {
                focused = false
                model.discover()
            }
            .buttonStyle(PrimaryButtonStyle())
            .disabled(
                model.address.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    || signIn.busy
            )
            .padding(.top, 20)
        }
    }

    private var skipSection: some View {
        VStack(alignment: .leading, spacing: 0) {
            Rectangle().fill(Color(.border)).frame(height: 1)
            Button {
                model.skip()
            } label: {
                HStack(spacing: 8) {
                    Text(L10n.string("ios.signin.no_server"))
                        .hailFont(15, weight: .semibold)
                    IconView(.chevronRight, size: 16)
                    Spacer(minLength: 0)
                }
                .foregroundStyle(Color(.accent))
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .padding(.top, resolving ? 8 : 20)
            Text(L10n.string("ios.signin.no_server.hint"))
                .hailSecondary()
                .padding(.bottom, resolving ? 8 : 12)
        }
    }
}
