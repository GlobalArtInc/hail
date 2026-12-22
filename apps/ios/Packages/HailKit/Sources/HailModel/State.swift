public struct CoreWire: Codable, Hashable, Sendable {
    public var status: CoreStatus
    public var dataDirReady: Bool

    public init(status: CoreStatus, dataDirReady: Bool) {
        self.status = status
        self.dataDirReady = dataDirReady
    }
}

public struct WireSecretStore: Codable, Hashable, Sendable {
    public var backend: SecretBackend
    public var reason: String?

    public init(backend: SecretBackend, reason: String?) {
        self.backend = backend
        self.reason = reason
    }
}

public struct WireServer: Codable, Hashable, Sendable {
    public var domain: String
    public var name: String
    public var devMode: Bool

    public init(domain: String, name: String, devMode: Bool) {
        self.domain = domain
        self.name = name
        self.devMode = devMode
    }
}

public struct WireSession: Codable, Hashable, Sendable {
    public var kind: WireSessionKind
    public var revoked: Bool
    public var server: WireServer?
    public var reachable: Bool

    public init(kind: WireSessionKind, revoked: Bool, server: WireServer?, reachable: Bool) {
        self.kind = kind
        self.revoked = revoked
        self.server = server
        self.reachable = reachable
    }
}

public struct WireUser: Codable, Hashable, Sendable {
    public var id: String?
    public var name: String
    public var email: String
    public var avatar: String?

    public init(id: String? = nil, name: String, email: String, avatar: String? = nil) {
        self.id = id
        self.name = name
        self.email = email
        self.avatar = avatar
    }
}

public struct WireManualDetails: Codable, Hashable, Sendable {
    public var displayName: String?
    public var username: String
    public var authUser: String?
    public var domain: String
    public var port: UInt16?
    public var transport: WireTransport
    public var srtp: WireSrtp

    public init(
        displayName: String?,
        username: String,
        authUser: String?,
        domain: String,
        port: UInt16?,
        transport: WireTransport,
        srtp: WireSrtp
    ) {
        self.displayName = displayName
        self.username = username
        self.authUser = authUser
        self.domain = domain
        self.port = port
        self.transport = transport
        self.srtp = srtp
    }
}

public struct WireRegistrationFailure: Codable, Hashable, Sendable {
    public var reason: WireRegistrationReason
    public var status: Int?
    public var text: String?

    public init(reason: WireRegistrationReason, status: Int?, text: String?) {
        self.reason = reason
        self.status = status
        self.text = text
    }
}

public struct WireAccount: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var kind: WireAccountKind
    public var label: String
    public var address: String
    public var authUser: String?
    public var locked: Bool
    public var status: WireAccountStatus
    public var registrationFailure: WireRegistrationFailure?
    public var manual: WireManualDetails?

    public init(
        id: String,
        kind: WireAccountKind,
        label: String,
        address: String,
        authUser: String?,
        locked: Bool,
        status: WireAccountStatus,
        manual: WireManualDetails?,
        registrationFailure: WireRegistrationFailure? = nil
    ) {
        self.id = id
        self.kind = kind
        self.label = label
        self.address = address
        self.authUser = authUser
        self.locked = locked
        self.status = status
        self.registrationFailure = registrationFailure
        self.manual = manual
    }
}

public struct WireDevice: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }
}

public struct WireRole: Codable, Hashable, Sendable {
    public var choice: String
    public var active: String?

    public init(choice: String, active: String?) {
        self.choice = choice
        self.active = active
    }
}

public struct WireAudio: Codable, Hashable, Sendable {
    public var available: Bool
    public var inputs: [WireDevice]
    public var outputs: [WireDevice]
    public var capture: WireRole
    public var playback: WireRole
    public var ring: WireRole

    public init(
        available: Bool,
        inputs: [WireDevice],
        outputs: [WireDevice],
        capture: WireRole,
        playback: WireRole,
        ring: WireRole
    ) {
        self.available = available
        self.inputs = inputs
        self.outputs = outputs
        self.capture = capture
        self.playback = playback
        self.ring = ring
    }
}

public struct WireTrace: Codable, Hashable, Sendable {
    public var on: Bool
    public var expiresAtMs: UInt64?

    public init(on: Bool, expiresAtMs: UInt64?) {
        self.on = on
        self.expiresAtMs = expiresAtMs
    }
}

public struct WireCallStats: Codable, Hashable, Sendable {
    public var codec: String?
    public var packetsSent: UInt64?
    public var packetsReceived: UInt64?
    public var packetsLost: UInt64?
    public var lossPercent: Double?
    public var jitterMs: Double?
    public var roundTripMs: Double?
    public var estimatedMos: Double?
    public var mediaPath: WireMediaPath?
    public var signalling: WireSignalling?
    public var mediaEncryption: WireMediaEncryption?
    public var localAddress: String?
    public var remoteAddress: String?

    public init(
        codec: String? = nil,
        packetsSent: UInt64? = nil,
        packetsReceived: UInt64? = nil,
        packetsLost: UInt64? = nil,
        lossPercent: Double? = nil,
        jitterMs: Double? = nil,
        roundTripMs: Double? = nil,
        estimatedMos: Double? = nil,
        mediaPath: WireMediaPath? = nil,
        signalling: WireSignalling? = nil,
        mediaEncryption: WireMediaEncryption? = nil,
        localAddress: String? = nil,
        remoteAddress: String? = nil
    ) {
        self.codec = codec
        self.packetsSent = packetsSent
        self.packetsReceived = packetsReceived
        self.packetsLost = packetsLost
        self.lossPercent = lossPercent
        self.jitterMs = jitterMs
        self.roundTripMs = roundTripMs
        self.estimatedMos = estimatedMos
        self.mediaPath = mediaPath
        self.signalling = signalling
        self.mediaEncryption = mediaEncryption
        self.localAddress = localAddress
        self.remoteAddress = remoteAddress
    }
}

public struct WireDiagnostics: Codable, Hashable, Sendable {
    public var trace: WireTrace
    public var stats: [String: WireCallStats]

    public init(trace: WireTrace, stats: [String: WireCallStats]) {
        self.trace = trace
        self.stats = stats
    }
}

public struct WireHistory: Codable, Hashable, Sendable {
    public var rev: UInt64
    public var seenUntilMs: UInt64

    public init(rev: UInt64, seenUntilMs: UInt64) {
        self.rev = rev
        self.seenUntilMs = seenUntilMs
    }
}

public struct WireState: Codable, Hashable, Sendable {
    public var core: CoreWire
    public var secretStore: WireSecretStore
    public var session: WireSession
    public var user: WireUser?
    public var signIn: WireSignIn
    public var accounts: [WireAccount]
    public var manualPolicy: WireManualPolicy
    public var calls: [WireCall]
    public var lastCallFailure: WireCallFailure?
    public var doNotDisturb: Bool
    public var audio: WireAudio
    public var diagnostics: WireDiagnostics
    public var history: WireHistory

    public init(
        core: CoreWire,
        secretStore: WireSecretStore,
        session: WireSession,
        user: WireUser?,
        signIn: WireSignIn,
        accounts: [WireAccount],
        manualPolicy: WireManualPolicy,
        calls: [WireCall],
        lastCallFailure: WireCallFailure?,
        doNotDisturb: Bool,
        audio: WireAudio,
        diagnostics: WireDiagnostics,
        history: WireHistory
    ) {
        self.core = core
        self.secretStore = secretStore
        self.session = session
        self.user = user
        self.signIn = signIn
        self.accounts = accounts
        self.manualPolicy = manualPolicy
        self.calls = calls
        self.lastCallFailure = lastCallFailure
        self.doNotDisturb = doNotDisturb
        self.audio = audio
        self.diagnostics = diagnostics
        self.history = history
    }
}
