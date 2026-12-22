import Foundation
import HailModel
import ImageIO
import UIKit
import os

protocol AvatarSource: Sendable {
    func avatarData(userId: String, token: String) async throws(CoreFailure) -> Data?
}

enum AvatarPicture {
    static let maxBytes = 512 * 1024
    static let maxPixels = 1024

    static func decode(_ data: Data?) async -> UIImage? {
        guard let data, !data.isEmpty, data.count <= maxBytes, fitsPixelLimit(data),
            let image = UIImage(data: data)
        else {
            return nil
        }
        return await image.byPreparingForDisplay() ?? image
    }

    private static func fitsPixelLimit(_ data: Data) -> Bool {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
            CGImageSourceGetCount(source) > 0,
            let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil)
                as? [CFString: Any],
            let width = properties[kCGImagePropertyPixelWidth] as? Int,
            let height = properties[kCGImagePropertyPixelHeight] as? Int
        else {
            return false
        }
        return width > 0 && height > 0 && width <= maxPixels && height <= maxPixels
    }
}

actor CoreAvatars: AvatarProviding {
    static let defaultCountLimit = 256

    private static let logger = Logger(subsystem: CoreLog.subsystem, category: "avatars")

    private let source: any AvatarSource
    private let cache = NSCache<NSString, UIImage>()
    private var flights: [AvatarKey: Task<UIImage?, Never>] = [:]
    private var generation = 0

    init(source: any AvatarSource, countLimit: Int = CoreAvatars.defaultCountLimit) {
        self.source = source
        cache.countLimit = countLimit
    }

    func picture(userId: String, token: String) async -> UIImage? {
        guard let key = AvatarKey(userId: userId, token: token) else {
            return nil
        }
        if let hit = cache.object(forKey: key.cacheKey as NSString) {
            return hit
        }
        if let flight = flights[key] {
            return await flight.value
        }
        let epoch = generation
        let source = source
        let flight = Task {
            let image = await Self.fetch(source, key)
            return self.finish(key, epoch: epoch, image: image)
        }
        flights[key] = flight
        return await flight.value
    }

    func reset() {
        generation &+= 1
        for flight in flights.values {
            flight.cancel()
        }
        flights.removeAll()
        cache.removeAllObjects()
    }

    private func finish(_ key: AvatarKey, epoch: Int, image: UIImage?) -> UIImage? {
        guard epoch == generation else {
            return nil
        }
        flights[key] = nil
        if let image {
            cache.setObject(image, forKey: key.cacheKey as NSString)
        }
        return image
    }

    private static func fetch(_ source: any AvatarSource, _ key: AvatarKey) async -> UIImage? {
        let data: Data?
        do {
            data = try await source.avatarData(userId: key.userId, token: key.token)
        } catch {
            logger.error("a picture was not available: \(error.logCode, privacy: .public)")
            return nil
        }
        guard let image = await AvatarPicture.decode(data) else {
            if data != nil {
                logger.error("a picture was refused: not a usable image")
            }
            return nil
        }
        return image
    }
}
