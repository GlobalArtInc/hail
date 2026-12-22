import SwiftUI

struct PersonAvatar: View {
    let name: String
    let hasName: Bool
    let fontSize: CGFloat
    let userId: String?
    let token: String?
    private let baseSide: CGFloat
    @ScaledMetric private var side: CGFloat

    init(
        name: String, hasName: Bool, diameter: CGFloat, fontSize: CGFloat,
        userId: String? = nil, token: String? = nil
    ) {
        self.name = name
        self.hasName = hasName
        self.fontSize = fontSize
        self.userId = userId
        self.token = token
        baseSide = diameter
        _side = ScaledMetric(wrappedValue: diameter, relativeTo: .body)
    }

    var body: some View {
        let initials = hasName ? PersonInitials.of(name) : ""
        Group {
            if initials.isEmpty {
                IconView(.user, size: baseSide * 0.5)
            } else {
                Text(initials)
                    .hailFont(fontSize, weight: .semibold, lineHeight: nil)
            }
        }
        .foregroundStyle(Color(.accent))
        .frame(width: min(side, baseSide * 1.6), height: min(side, baseSide * 1.6))
        .background(Color(.accentSoft), in: Circle())
        .avatarPicture(userId: userId, token: token)
        .accessibilityHidden(true)
    }
}
