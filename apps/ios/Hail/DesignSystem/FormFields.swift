import SwiftUI

struct FieldChrome: ViewModifier {
    var invalid = false
    var locked = false

    func body(content: Content) -> some View {
        content
            .hailFont(16)
            .padding(.horizontal, 12)
            .frame(minHeight: 48)
            .background(
                locked ? Color(.surface2) : Color(.surface), in: RoundedRectangle(cornerRadius: 8)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 8)
                    .strokeBorder(
                        invalid ? Color(.danger) : Color(.borderStrong),
                        lineWidth: invalid ? 2 : 1)
            )
    }
}

extension View {
    func fieldChrome(invalid: Bool = false, locked: Bool = false) -> some View {
        modifier(FieldChrome(invalid: invalid, locked: locked))
    }
}

struct FieldLabel: View {
    let text: String
    var optional = false

    var body: some View {
        HStack(spacing: 4) {
            Text(text)
                .hailFont(14, weight: .semibold)
            if optional {
                Text(L10n.string("ios.signin.password.optional"))
                    .hailSecondary()
            }
        }
        .padding(.bottom, 6)
    }
}

struct SecretInput: View {
    let label: String
    var optional = false
    @Binding var text: String
    var contentType: UITextContentType = .password
    var focus: FocusState<String?>.Binding
    let name: String
    var submitLabel: SubmitLabel = .go
    var onSubmit: () -> Void = {}
    @State private var revealed = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            FieldLabel(text: label, optional: optional)
            HStack(spacing: 0) {
                Group {
                    if revealed {
                        TextField(String(), text: $text)
                    } else {
                        SecureField(String(), text: $text)
                    }
                }
                .textContentType(contentType)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .focused(focus, equals: name)
                .submitLabel(submitLabel)
                .onSubmit(onSubmit)
                .accessibilityLabel(label)
                Button {
                    revealed.toggle()
                } label: {
                    Text(
                        L10n.string(
                            revealed ? "ios.signin.password.hide" : "ios.signin.password.show")
                    )
                    .hailFont(15, weight: .semibold)
                    .foregroundStyle(Color(.accent))
                    .frame(minWidth: 44, minHeight: 44)
                }
                .accessibilityLabel(
                    L10n.string(
                        revealed
                            ? "ios.signin.password.hide_label" : "ios.signin.password.show_label"
                    ))
            }
            .padding(.trailing, -6)
            .fieldChrome()
        }
    }
}
