public struct WireMethod: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var label: String
    public var kind: WireMethodKind

    public init(id: String, label: String, kind: WireMethodKind) {
        self.id = id
        self.label = label
        self.kind = kind
    }
}

public struct WireChoiceOption: Codable, Hashable, Sendable {
    public var value: String
    public var label: String

    public init(value: String, label: String) {
        self.value = value
        self.label = label
    }
}

public struct WireField: Codable, Hashable, Sendable {
    public var name: String
    public var label: String
    public var kind: WireFieldKind
    public var required: Bool
    public var options: [WireChoiceOption]?

    public init(
        name: String,
        label: String,
        kind: WireFieldKind,
        required: Bool,
        options: [WireChoiceOption]?
    ) {
        self.name = name
        self.label = label
        self.kind = kind
        self.required = required
        self.options = options
    }
}

public struct WireStepError: Codable, Hashable, Sendable {
    public var code: String
    public var message: String

    public init(code: String, message: String) {
        self.code = code
        self.message = message
    }
}

public struct WireChallenge: Codable, Hashable, Sendable {
    public var stepId: String
    public var message: String?
    public var error: WireStepError?
    public var fields: [WireField]

    public init(stepId: String, message: String?, error: WireStepError?, fields: [WireField]) {
        self.stepId = stepId
        self.message = message
        self.error = error
        self.fields = fields
    }
}

public struct WireSignIn: Codable, Hashable, Sendable {
    public var step: WireSignInStep
    public var address: String
    public var domain: String?
    public var organisation: String?
    public var methods: [WireMethod]
    public var challenge: WireChallenge?
    public var failure: WireSignInFailure?
    public var requiredVersion: String?
    public var busy: Bool
    public var retryAfterSecs: Int?

    public init(
        step: WireSignInStep,
        address: String,
        domain: String?,
        organisation: String?,
        methods: [WireMethod],
        challenge: WireChallenge?,
        failure: WireSignInFailure?,
        requiredVersion: String?,
        busy: Bool,
        retryAfterSecs: Int? = nil
    ) {
        self.step = step
        self.address = address
        self.domain = domain
        self.organisation = organisation
        self.methods = methods
        self.challenge = challenge
        self.failure = failure
        self.requiredVersion = requiredVersion
        self.busy = busy
        self.retryAfterSecs = retryAfterSecs
    }
}
