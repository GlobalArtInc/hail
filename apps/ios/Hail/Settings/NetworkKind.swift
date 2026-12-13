import Network

enum NetworkKind: Equatable, Sendable {
    case wifi
    case cellular
    case wired
    case other
    case offline

    init(_ path: NWPath) {
        guard path.status == .satisfied else {
            self = .offline
            return
        }
        if path.usesInterfaceType(.wifi) {
            self = .wifi
        } else if path.usesInterfaceType(.cellular) {
            self = .cellular
        } else if path.usesInterfaceType(.wiredEthernet) {
            self = .wired
        } else {
            self = .other
        }
    }

    static func updates() -> AsyncStream<NetworkKind> {
        AsyncStream { continuation in
            let monitor = NWPathMonitor()
            monitor.pathUpdateHandler = { path in
                continuation.yield(NetworkKind(path))
            }
            continuation.onTermination = { _ in
                monitor.cancel()
            }
            monitor.start(queue: DispatchQueue(label: "dev.globalart.hail.settings.network"))
        }
    }

    var titleKey: String {
        switch self {
        case .wifi: "ios.settings.network.wifi"
        case .cellular: "ios.settings.network.cellular"
        case .wired: "ios.settings.network.wired"
        case .other: "ios.settings.network.other"
        case .offline: "ios.settings.network.offline"
        }
    }

    var glyph: SettingsGlyph? {
        switch self {
        case .wifi: .wifi
        case .cellular: .cellular
        case .wired: .ethernet
        case .other, .offline: nil
        }
    }
}
