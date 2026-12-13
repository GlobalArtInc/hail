extension WireAccount {
    public var extensionNumber: String? {
        var user = address.split(separator: "@", maxSplits: 1).first.map(String.init) ?? ""
        for scheme in ["sips:", "sip:"] where user.lowercased().hasPrefix(scheme) {
            user.removeFirst(scheme.count)
            break
        }
        return user.isEmpty ? nil : user
    }

    public var callFromTitle: String {
        guard let extensionNumber else {
            return label
        }
        guard !label.isEmpty else {
            return extensionNumber
        }
        return "\(label) · \(extensionNumber)"
    }
}
