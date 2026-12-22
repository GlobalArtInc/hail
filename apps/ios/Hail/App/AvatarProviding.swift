import SwiftUI

struct AvatarKey: Hashable, Sendable {
    let userId: String
    let token: String

    init?(userId: String?, token: String?) {
        guard let userId, !userId.isEmpty, let token, !token.isEmpty else {
            return nil
        }
        self.userId = userId
        self.token = token
    }

    var cacheKey: String { "\(userId)|\(token)" }
}

protocol AvatarProviding: Sendable {
    func picture(userId: String, token: String) async -> UIImage?
    func reset() async
}

struct NoAvatars: AvatarProviding {
    func picture(userId: String, token: String) async -> UIImage? { nil }

    func reset() async {}
}

extension EnvironmentValues {
    @Entry var avatars: any AvatarProviding = NoAvatars()
}
