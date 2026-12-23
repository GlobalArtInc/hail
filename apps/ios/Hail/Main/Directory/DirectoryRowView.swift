import HailModel
import SwiftUI

struct DirectoryRowView: View {
    let entry: WireDirectoryEntry
    let query: String
    let canCall: Bool
    let open: () -> Void
    let call: () -> Void

    private var hasNumber: Bool { !entry.extensions.isEmpty }

    var body: some View {
        HStack(spacing: 4) {
            Button(action: open) {
                HStack(spacing: 12) {
                    PersonAvatar(
                        name: entry.name, hasName: true, diameter: 44, fontSize: 15,
                        userId: entry.id, token: entry.avatar)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(highlighted)
                            .hailFont(16, weight: .medium)
                            .multilineTextAlignment(.leading)
                        if let meta = metaLine {
                            Text(verbatim: meta)
                                .hailSecondary()
                                .multilineTextAlignment(.leading)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .padding(.vertical, 4)
                .frame(minHeight: 64)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(spoken)
            .accessibilityAddTraits(.isButton)
            FavouriteButton(person: ContactPerson(directory: entry))
            if hasNumber {
                Button(action: call) {
                    IconView(.phone, size: 20)
                        .foregroundStyle(canCall ? Color(.accent) : Color(.textDisabled))
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .disabled(!canCall)
                .accessibilityLabel(L10n.format("ios.directory.call", entry.name))
            }
        }
        .padding(.leading, 16)
        .padding(.trailing, 4)
        .frame(minHeight: 64)
        .overlay(alignment: .top) {
            Rectangle().fill(Color(.border)).frame(height: 1)
        }
    }

    private var highlighted: AttributedString {
        let split = MatchSplit(name: entry.name, query: query)
        var text = AttributedString(split.before)
        var match = AttributedString(split.match)
        match.inlinePresentationIntent = .stronglyEmphasized
        text += match
        text += AttributedString(split.after)
        return text
    }

    private var metaLine: String? {
        var parts: [String] = []
        if let department = entry.department?.trimmingCharacters(in: .whitespacesAndNewlines),
            !department.isEmpty
        {
            parts.append(department)
        }
        if hasNumber {
            parts.append(
                L10n.format("ios.contact.ext", entry.extensions.joined(separator: ", ")))
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private var spoken: String {
        [entry.name, metaLine].compactMap { $0 }.joined(separator: ", ")
    }
}
