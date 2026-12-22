#if DEBUG
    import UIKit

    struct MockAvatars: AvatarProviding {
        private static let hues: [CGFloat] = [0.58, 0.08, 0.38, 0.78, 0.97]

        func picture(userId: String, token: String) async -> UIImage? {
            let bucket = token.unicodeScalars.reduce(0) { ($0 &+ Int($1.value)) % Self.hues.count }
            let hue = Self.hues[bucket]
            let side: CGFloat = 256
            let format = UIGraphicsImageRendererFormat()
            format.scale = 1
            let renderer = UIGraphicsImageRenderer(
                size: CGSize(width: side, height: side), format: format)
            return renderer.image { context in
                UIColor(hue: hue, saturation: 0.35, brightness: 0.95, alpha: 1).setFill()
                context.fill(CGRect(x: 0, y: 0, width: side, height: side))
                UIColor(hue: hue, saturation: 0.7, brightness: 0.55, alpha: 1).setFill()
                context.cgContext.fillEllipse(in: CGRect(x: 88, y: 52, width: 80, height: 80))
                context.cgContext.fillEllipse(in: CGRect(x: 36, y: 150, width: 184, height: 180))
            }
        }

        func reset() async {}
    }
#endif
