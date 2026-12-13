import Foundation

public enum ServerAddress {
    public static func isPlainHTTP(_ text: String) -> Bool {
        text.trimmingCharacters(in: .whitespacesAndNewlines).lowercased().hasPrefix("http://")
    }
}
