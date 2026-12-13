import SwiftUI

struct SignOutConfirmation: ViewModifier {
    @Binding var isPresented: Bool
    let organisation: String
    let confirm: () -> Void

    func body(content: Content) -> some View {
        content.sheet(isPresented: $isPresented) {
            ConfirmationSheet(
                title: organisation.isEmpty
                    ? L10n.string("ios.settings.sign_out.title_plain")
                    : L10n.format("ios.settings.sign_out.title", organisation),
                message: L10n.string("ios.settings.sign_out.body"),
                detail: organisation.isEmpty
                    ? nil : L10n.format("ios.settings.sign_out.calls", organisation),
                confirmTitle: L10n.string("ios.settings.sign_out"),
                confirm: {
                    isPresented = false
                    confirm()
                },
                cancel: { isPresented = false })
        }
    }
}

extension View {
    func signOutConfirmation(
        isPresented: Binding<Bool>, organisation: String, confirm: @escaping () -> Void
    ) -> some View {
        modifier(
            SignOutConfirmation(
                isPresented: isPresented, organisation: organisation, confirm: confirm))
    }
}
