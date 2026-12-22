import Foundation
import HailModel
import Testing
import UIKit
import os

final class FakeAvatarSource: AvatarSource {
    private let calls = OSAllocatedUnfairLock(initialState: 0)
    private let answer: Result<Data?, CoreFailure>
    private let delay: Duration

    init(_ answer: Result<Data?, CoreFailure>, delay: Duration = .zero) {
        self.answer = answer
        self.delay = delay
    }

    var callCount: Int { calls.withLock { $0 } }

    func avatarData(userId: String, token: String) async throws(CoreFailure) -> Data? {
        calls.withLock { $0 += 1 }
        try? await Task.sleep(for: delay)
        return try answer.get()
    }
}

struct AvatarTests {
    private static let userId = "7d0c1a52-3f6e-4c53-9d0b-2f4f6a1b8c10"
    private static let token = "h0123456789abcdef"

    private static func jpeg(side: Int) -> Data {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let renderer = UIGraphicsImageRenderer(
            size: CGSize(width: side, height: side), format: format)
        return renderer.jpegData(withCompressionQuality: 0.8) { context in
            UIColor.systemTeal.setFill()
            context.fill(CGRect(x: 0, y: 0, width: side, height: side))
        }
    }

    @Test func theKeyNeedsBothParts() {
        #expect(AvatarKey(userId: nil, token: Self.token) == nil)
        #expect(AvatarKey(userId: Self.userId, token: nil) == nil)
        #expect(AvatarKey(userId: "", token: Self.token) == nil)
        #expect(AvatarKey(userId: Self.userId, token: "") == nil)
        let key = AvatarKey(userId: "u", token: "t")
        #expect(key?.cacheKey == "u|t")
    }

    @Test func aValidJpegIsDecoded() async {
        let image = await AvatarPicture.decode(Self.jpeg(side: 64))
        #expect(image != nil)
        let edge = await AvatarPicture.decode(Self.jpeg(side: AvatarPicture.maxPixels))
        #expect(edge != nil)
    }

    @Test func garbageAndOversizePicturesAreRejected() async {
        #expect(await AvatarPicture.decode(nil) == nil)
        #expect(await AvatarPicture.decode(Data()) == nil)
        #expect(await AvatarPicture.decode(Data("not an image".utf8)) == nil)
        let tooLarge = Data(count: AvatarPicture.maxBytes + 1)
        #expect(await AvatarPicture.decode(tooLarge) == nil)
        let tooWide = Self.jpeg(side: AvatarPicture.maxPixels + 1)
        #expect(tooWide.count < AvatarPicture.maxBytes)
        #expect(await AvatarPicture.decode(tooWide) == nil)
    }

    @Test func aSecondRequestIsServedFromTheCache() async {
        let source = FakeAvatarSource(.success(Self.jpeg(side: 64)))
        let avatars = CoreAvatars(source: source)
        let first = await avatars.picture(userId: Self.userId, token: Self.token)
        let second = await avatars.picture(userId: Self.userId, token: Self.token)
        #expect(first != nil)
        #expect(first === second)
        #expect(source.callCount == 1)
        _ = await avatars.picture(userId: Self.userId, token: "h0000000000000000")
        #expect(source.callCount == 2)
    }

    @Test func concurrentRequestsShareOneCoreCall() async {
        let source = FakeAvatarSource(.success(Self.jpeg(side: 64)), delay: .milliseconds(100))
        let avatars = CoreAvatars(source: source)
        async let one = avatars.picture(userId: Self.userId, token: Self.token)
        async let two = avatars.picture(userId: Self.userId, token: Self.token)
        let pair = await (one, two)
        #expect(pair.0 != nil)
        #expect(pair.0 === pair.1)
        #expect(source.callCount == 1)
    }

    @Test func aFailureGivesNothingAndIsNotRemembered() async {
        let failing = FakeAvatarSource(.failure(.code(.unavailable)))
        let avatars = CoreAvatars(source: failing)
        #expect(await avatars.picture(userId: Self.userId, token: Self.token) == nil)
        #expect(await avatars.picture(userId: Self.userId, token: Self.token) == nil)
        #expect(failing.callCount == 2)
        let missing = FakeAvatarSource(.success(nil))
        let other = CoreAvatars(source: missing)
        #expect(await other.picture(userId: Self.userId, token: Self.token) == nil)
        #expect(missing.callCount == 1)
    }

    @Test func aMissingKeyMakesNoCoreCall() async {
        let source = FakeAvatarSource(.success(Self.jpeg(side: 64)))
        let avatars = CoreAvatars(source: source)
        #expect(await avatars.picture(userId: "", token: Self.token) == nil)
        #expect(source.callCount == 0)
    }

    @Test func resetDropsTheCachedPictures() async {
        let source = FakeAvatarSource(.success(Self.jpeg(side: 64)))
        let avatars = CoreAvatars(source: source)
        _ = await avatars.picture(userId: Self.userId, token: Self.token)
        await avatars.reset()
        _ = await avatars.picture(userId: Self.userId, token: Self.token)
        #expect(source.callCount == 2)
    }

    @Test func theCoreGetsTheCachesDirectory() {
        let directory = FileManager.default.temporaryDirectory
        let settings = CoreEnvironment.settings(
            directory: directory, trust: CoreEnvironment.releaseTrust, cacheDirectory: directory)
        #expect(settings.cacheDir == directory.path(percentEncoded: false))
        let bare = CoreEnvironment.settings(
            directory: directory, trust: CoreEnvironment.releaseTrust)
        #expect(bare.cacheDir == nil)
        #expect(CoreEnvironment.cachesDirectory() != nil)
    }
}
