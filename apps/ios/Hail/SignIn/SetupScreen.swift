import HailModel
import SwiftUI

struct SetupScreen: View {
    let state: WireState
    let encrypted: Bool
    let finish: () -> Void
    @State private var showsContinue = false

    private var domain: String {
        state.session.server?.domain ?? SignInModel.domain(of: state.signIn)
    }

    private var allRegistered: Bool {
        !state.accounts.isEmpty && state.accounts.allSatisfy { $0.status == .registered }
    }

    var body: some View {
        VStack(spacing: 0) {
            ScrollingPage(showsFooter: true) {
                VStack(alignment: .leading, spacing: 0) {
                    ServerChip(domain: domain, encrypted: encrypted, onCard: true)
                    Text(L10n.string("ios.signin.setup.title"))
                        .hailTitle()
                        .accessibilityAddTraits(.isHeader)
                        .padding(.top, 20)
                        .padding(.bottom, 16)
                    progress
                    Text(L10n.string("ios.signin.setup.slow"))
                        .hailSecondary()
                        .padding(.top, 8)
                        .padding(.horizontal, 16)
                    if showsContinue {
                        Button(L10n.string("ios.signin.continue"), action: finish)
                            .buttonStyle(SecondaryButtonStyle())
                            .padding(.top, 20)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 16)
                .padding(.top, 12)
            }
        }
        .background(Color(.bg))
        .task {
            do {
                try await Task.sleep(for: .seconds(10))
                showsContinue = true
            } catch {
                return
            }
        }
    }

    private var progress: some View {
        VStack(spacing: 0) {
            row(
                icon: .check, tint: Color(.success),
                text: state.user.map { L10n.format("ios.signin.setup.signed_in", $0.name) }
                    ?? L10n.string("ios.signin.setup.signed_in_anon"))
            if !state.accounts.isEmpty {
                divider
                row(
                    icon: .check, tint: Color(.success),
                    text: L10n.plural("ios.signin.setup.accounts", count: state.accounts.count))
            }
            divider
            row(
                icon: allRegistered ? .check : .clock,
                tint: allRegistered ? Color(.success) : Color(.accent),
                text: L10n.string("ios.signin.setup.registering"))
        }
        .background(Color(.surface), in: RoundedRectangle(cornerRadius: 12))
        .clipShape(RoundedRectangle(cornerRadius: 12))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L10n.string("ios.signin.setup.progress"))
    }

    private var divider: some View {
        Rectangle().fill(Color(.border)).frame(height: 1)
    }

    private func row(icon: Icon, tint: Color, text: String) -> some View {
        HStack(spacing: 12) {
            IconView(icon, size: 20)
                .foregroundStyle(tint)
            Text(text)
                .hailBody()
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 52)
        .accessibilityElement(children: .combine)
    }
}
