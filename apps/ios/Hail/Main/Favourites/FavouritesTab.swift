import SwiftUI

struct FavouritesTab: View {
    let context: MainContext
    let active: Bool

    var body: some View {
        VStack(spacing: 0) {
            MainHeader(accounts: context.state.accounts, openSettings: context.openSettings)
            LargeTitle(text: L10n.string("ios.tab.favourites"))
            EmptyState(
                icon: .star,
                title: L10n.string("ios.favourites.empty.title"),
                message: L10n.string("ios.favourites.empty.body"),
                actionTitle: L10n.string("ios.favourites.empty.action")
            ) {
                context.select(.directory)
            }
        }
        .background(Color(.surface))
    }
}
