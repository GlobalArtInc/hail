import Foundation

enum AppStoreLink {
    static let productId: String? = nil

    static var url: URL? {
        productId.flatMap { URL(string: "itms-apps://apps.apple.com/app/id\($0)") }
    }
}
