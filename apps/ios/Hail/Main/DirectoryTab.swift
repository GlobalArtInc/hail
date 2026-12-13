import SwiftUI

struct DirectoryTab: View {
    let context: MainContext
    @State private var query = ""

    var body: some View {
        VStack(spacing: 0) {
            MainHeader(accounts: context.state.accounts, openSettings: context.openSettings)
            LargeTitle(text: L10n.string("ios.tab.directory"))
            searchField
            EmptyState(
                icon: .users,
                title: L10n.string("ios.directory.idle.title"),
                message: L10n.string("ios.directory.idle.body"))
        }
        .background(Color(.surface))
    }

    private var searchField: some View {
        HStack(spacing: 8) {
            IconView(.search, size: 20)
                .foregroundStyle(Color(.text2))
            TextField(
                String(), text: $query,
                prompt: Text(L10n.string("ios.directory.search.placeholder"))
                    .foregroundStyle(Color(.text2))
            )
            .hailFont(16)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .submitLabel(.search)
            .accessibilityLabel(L10n.string("ios.directory.search.placeholder"))
        }
        .padding(.horizontal, 12)
        .frame(minHeight: 44)
        .background(Color(.surface2), in: RoundedRectangle(cornerRadius: 10))
        .padding(.horizontal, 16)
        .padding(.bottom, 8)
    }
}
