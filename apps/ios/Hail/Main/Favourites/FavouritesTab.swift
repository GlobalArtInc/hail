import Foundation
import HailModel
import SwiftUI

@MainActor
@Observable
final class Favourites {
    private(set) var people: [ContactPerson] = []
    private var owner: [String]?
    var failed = false

    private var file: URL {
        URL.applicationSupportDirectory.appending(path: "HailFavourites.json")
    }

    func load(owner: [String]) {
        self.owner = owner
        people = []
        guard !owner.isEmpty, FileManager.default.fileExists(atPath: file.path) else { return }
        do {
            let data = try Data(contentsOf: file)
            people =
                try JSONDecoder().decode([[String]: [ContactPerson]].self, from: data)[owner] ?? []
        } catch {
            failed = true
        }
    }

    func contains(_ person: ContactPerson) -> Bool {
        people.contains { $0.favouriteID == person.favouriteID }
    }

    func toggle(_ person: ContactPerson) {
        guard let owner, !owner.isEmpty else { return }
        do {
            var records: [[String]: [ContactPerson]] = [:]
            if FileManager.default.fileExists(atPath: file.path) {
                records = try JSONDecoder().decode(
                    [[String]: [ContactPerson]].self, from: Data(contentsOf: file))
            }
            var updated = people
            if contains(person) {
                updated.removeAll { $0.favouriteID == person.favouriteID }
            } else {
                updated.append(person)
            }
            records[owner] = updated
            try FileManager.default.createDirectory(
                at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
            try JSONEncoder().encode(records).write(
                to: file, options: [.atomic, .completeFileProtection])
            people = updated
        } catch {
            failed = true
        }
    }
}

extension ContactPerson {
    var favouriteID: [String] {
        if let userId { return ["directory", userId] }
        return ["history", preferredAccountId ?? "", numbers.first?.dialTarget ?? ""]
    }
}

struct FavouriteButton: View {
    @Environment(Favourites.self) private var favourites
    let person: ContactPerson

    var body: some View {
        let saved = favourites.contains(person)
        Button {
            favourites.toggle(person)
        } label: {
            Image(systemName: saved ? "star.fill" : "star")
                .foregroundStyle(saved ? Color.orange : Color(.text2))
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(L10n.string(saved ? "ios.favourites.remove" : "ios.favourites.add"))
        .accessibilityValue(person.name)
    }
}

struct FavouritesTab: View {
    let context: MainContext
    @Environment(Favourites.self) private var favourites
    @AppStorage(PreferenceKey.callFromAccountId) private var line: String?
    @State private var contact: ContactPerson?
    @State private var placer = CallPlacer()

    var body: some View {
        VStack(spacing: 0) {
            MainHeader(accounts: context.state.accounts, openSettings: context.openSettings)
            LargeTitle(text: L10n.string("ios.tab.favourites"))
            if favourites.people.isEmpty {
                EmptyState(
                    icon: .star,
                    title: L10n.string("ios.favourites.empty.title"),
                    message: L10n.string("ios.favourites.empty.body"),
                    actionTitle: L10n.string("ios.favourites.empty.action")
                ) { context.select(.directory) }
            } else {
                ScrollView {
                    LazyVGrid(
                        columns: [GridItem(.adaptive(minimum: 144), spacing: 12)], spacing: 12
                    ) {
                        ForEach(favourites.people, id: \.favouriteID) { person in
                            tile(person)
                        }
                    }.padding(.horizontal, 16)
                    Button(L10n.string("ios.favourites.empty.action")) {
                        context.select(.directory)
                    }
                    .frame(minHeight: 48)
                }
            }
        }
        .background(Color(.surface))
        .navigationDestination(item: $contact) { person in
            ContactDetailView(
                context: context, person: person, backTitle: L10n.string("ios.tab.favourites"))
        }
        .dialFailedAlert(placer)
    }

    private func tile(_ person: ContactPerson) -> some View {
        let account = DialAccounts.pick(
            accounts: context.state.accounts,
            preferredId: person.preferredAccountId, rememberedId: line)
        return VStack(spacing: 8) {
            Button {
                contact = person
            } label: {
                VStack(spacing: 6) {
                    PersonAvatar(
                        name: person.name, hasName: person.hasName, diameter: 58,
                        fontSize: 21, userId: person.userId, token: person.avatar)
                    Text(person.name).hailFont(16, weight: .semibold).lineLimit(
                        2, reservesSpace: true)
                    if let number = person.numbers.first {
                        Text(number.value).hailSecondary().lineLimit(1)
                    }
                }.frame(maxWidth: .infinity)
            }.buttonStyle(.plain).accessibilityIdentifier("favouriteContact")
            if let number = person.numbers.first {
                Button {
                    guard let account, account.status == .registered else { return }
                    placer.place(
                        using: context.callActions, accountId: account.id, target: number.dialTarget
                    )
                } label: {
                    Label(L10n.string("ios.keypad.call"), systemImage: "phone.fill")
                        .hailFont(15, weight: .semibold)
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .background(Color(.surface), in: Capsule())
                }
                .accessibilityLabel(L10n.format("ios.favourites.call", person.name))
                .disabled(account?.status != .registered || placer.dialing)
            }
        }.padding(12).background(Color(.surface2), in: RoundedRectangle(cornerRadius: 22))
    }
}
