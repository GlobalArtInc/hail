import Foundation
import HailModel

enum CallDirectory {
    static let limit = 8

    @MainActor
    static func search(store: Store) -> CallDirectorySearch {
        { text in
            let value = try await store.execute(
                .directorySearch(text: text, cursor: nil, limit: limit))
            let data = try JSONEncoder().encode(value)
            let result = try JSONDecoder().decode(WireDirectoryResult.self, from: data)
            switch result {
            case .page(let page):
                return page.entries.compactMap(CallMatch.init)
            case .superseded:
                throw CancellationError()
            case .rateLimited, .unavailable, .unknown:
                throw CoreFailure.code(.unavailable)
            }
        }
    }
}
