import HailModel
import SwiftUI

extension EnvironmentValues {
    @Entry var sessionRevoked = false
}

struct DismissesWhenRevoked: ViewModifier {
    @Environment(\.sessionRevoked) private var revoked
    let dismiss: () -> Void

    func body(content: Content) -> some View {
        content.onChange(of: revoked) { _, current in
            if current {
                dismiss()
            }
        }
    }
}

struct RevokedPresenter: ViewModifier {
    let state: WireState
    @Environment(\.settingsActions) private var actions
    @State private var failed = false

    private var isRevoked: Bool {
        state.session.revoked
    }

    func body(content: Content) -> some View {
        content.sheet(isPresented: Binding(get: { isRevoked }, set: { _ in })) {
            RevokedSheet(
                organisation: state.session.server?.name ?? state.session.server?.domain ?? "",
                failed: failed
            ) {
                Task { await acknowledge() }
            }
            .interactiveDismissDisabled()
        }
    }

    private func acknowledge() async {
        do {
            try await actions.acknowledgeRevoked()
            failed = false
        } catch {
            failed = true
        }
    }
}

struct RevokedSheet: View {
    let organisation: String
    let failed: Bool
    let acknowledge: () -> Void

    var body: some View {
        VStack(spacing: 8) {
            IconView(.alert, size: 28)
                .foregroundStyle(Color(.danger))
                .frame(width: 56, height: 56)
                .background(Color(.dangerSoft), in: Circle())
            Text(L10n.string("ios.settings.revoked.title"))
                .hailFont(20, weight: .semibold, lineHeight: 1.25)
                .accessibilityAddTraits(.isHeader)
                .padding(.top, 4)
            Text(
                organisation.isEmpty
                    ? L10n.string("ios.settings.revoked.body_plain")
                    : L10n.format("ios.settings.revoked.body", organisation)
            )
            .hailBody()
            .multilineTextAlignment(.center)
            Text(L10n.string("ios.settings.revoked.call"))
                .hailSecondary()
                .multilineTextAlignment(.center)
            if failed {
                FailureCallout()
                    .padding(.top, 8)
            }
            Button(L10n.string("ios.settings.revoked.ok"), action: acknowledge)
                .buttonStyle(PrimaryButtonStyle())
                .padding(.top, 16)
        }
        .frame(maxWidth: .infinity)
        .sheetContent()
    }
}

extension View {
    func revokedSheet(state: WireState) -> some View {
        modifier(RevokedPresenter(state: state))
    }

    func dismissesWhenRevoked(_ dismiss: @escaping () -> Void) -> some View {
        modifier(DismissesWhenRevoked(dismiss: dismiss))
    }
}
