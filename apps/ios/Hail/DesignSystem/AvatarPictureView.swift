import SwiftUI

struct AvatarPictureView: View {
    let key: AvatarKey?

    @Environment(\.avatars) private var avatars
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var loaded: Loaded?

    private struct Loaded {
        let key: AvatarKey
        let image: UIImage
    }

    var body: some View {
        Color.clear
            .overlay {
                if let loaded, loaded.key == key {
                    Image(uiImage: loaded.image)
                        .resizable()
                        .scaledToFill()
                        .transition(.opacity)
                }
            }
            .clipShape(Circle())
            .accessibilityHidden(true)
            .task(id: key) { await load() }
    }

    private func load() async {
        guard let key else {
            loaded = nil
            return
        }
        if loaded?.key == key {
            return
        }
        guard let image = await avatars.picture(userId: key.userId, token: key.token),
            !Task.isCancelled
        else {
            return
        }
        withAnimation(reduceMotion ? nil : .easeIn(duration: 0.2)) {
            loaded = Loaded(key: key, image: image)
        }
    }
}

extension View {
    func avatarPicture(userId: String?, token: String?) -> some View {
        overlay {
            AvatarPictureView(key: AvatarKey(userId: userId, token: token))
        }
    }
}
