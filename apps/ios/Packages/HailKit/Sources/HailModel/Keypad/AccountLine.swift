extension WireAccount {
    public var lineNumber: String {
        guard let user = extensionNumber else {
            return address
        }
        if user.allSatisfy({ "0123456789*#+".contains($0) }) {
            return user
        }
        var bare = address
        for scheme in ["sips:", "sip:"] where bare.lowercased().hasPrefix(scheme) {
            bare.removeFirst(scheme.count)
            break
        }
        return bare
    }

    public var keypadTitle: String {
        label.isEmpty ? lineNumber : "\(label) · \(lineNumber)"
    }
}
