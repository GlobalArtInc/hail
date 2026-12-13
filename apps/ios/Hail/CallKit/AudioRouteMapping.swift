import AVFoundation

struct AudioPortInfo: Equatable, Sendable {
    let uid: String
    let type: AVAudioSession.Port
    let name: String
}

extension AudioPortInfo {
    init(port: AVAudioSessionPortDescription) {
        self.init(uid: port.uid, type: port.portType, name: port.portName)
    }
}

enum AudioRouteTarget: Equatable, Sendable {
    case receiver
    case speaker
    case input(String)
    case output(String)

    private static let inputPrefix = "input:"
    private static let outputPrefix = "output:"

    init?(id: String) {
        switch id {
        case "receiver":
            self = .receiver
        case "speaker":
            self = .speaker
        default:
            if let uid = Self.uid(of: id, prefix: Self.inputPrefix) {
                self = .input(uid)
            } else if let uid = Self.uid(of: id, prefix: Self.outputPrefix) {
                self = .output(uid)
            } else {
                return nil
            }
        }
    }

    var id: String {
        switch self {
        case .receiver: "receiver"
        case .speaker: "speaker"
        case .input(let uid): Self.inputPrefix + uid
        case .output(let uid): Self.outputPrefix + uid
        }
    }

    private static func uid(of id: String, prefix: String) -> String? {
        guard id.hasPrefix(prefix) else {
            return nil
        }
        let uid = String(id.dropFirst(prefix.count))
        return uid.isEmpty ? nil : uid
    }
}

enum AudioRouteMapping {
    static func kind(of type: AVAudioSession.Port) -> AudioRouteKind {
        switch type {
        case .builtInReceiver, .builtInMic:
            .receiver
        case .builtInSpeaker:
            .speaker
        case .bluetoothHFP, .bluetoothLE, .bluetoothA2DP:
            .bluetooth
        case .headphones, .headsetMic:
            .wired
        default:
            .other
        }
    }

    static func isExternal(_ kind: AudioRouteKind) -> Bool {
        switch kind {
        case .receiver, .speaker: false
        case .bluetooth, .wired, .other: true
        }
    }

    static func snapshot(
        outputs: [AudioPortInfo], inputs: [AudioPortInfo], hasReceiver: Bool,
        receiverName: String, speakerName: String
    ) -> AudioRouteSnapshot {
        var routes: [AudioRoute] = []
        if hasReceiver {
            routes.append(
                AudioRoute(id: AudioRouteTarget.receiver.id, kind: .receiver, name: receiverName))
        }
        routes.append(
            AudioRoute(id: AudioRouteTarget.speaker.id, kind: .speaker, name: speakerName))
        for input in inputs where isExternal(kind(of: input.type)) {
            let id = AudioRouteTarget.input(input.uid).id
            if !routes.contains(where: { $0.id == id }) {
                routes.append(AudioRoute(id: id, kind: kind(of: input.type), name: input.name))
            }
        }
        var currentId: String?
        for output in outputs {
            let id = place(output, in: &routes)
            if currentId == nil {
                currentId = id
            }
        }
        return AudioRouteSnapshot(routes: routes, currentId: currentId)
    }

    private static func place(_ output: AudioPortInfo, in routes: inout [AudioRoute]) -> String? {
        let outputKind = kind(of: output.type)
        switch outputKind {
        case .receiver:
            return routes.first(where: { $0.kind == .receiver })?.id
        case .speaker:
            return AudioRouteTarget.speaker.id
        case .bluetooth, .wired, .other:
            break
        }
        let inputId = AudioRouteTarget.input(output.uid).id
        if let matched = routes.first(where: { $0.id == inputId })
            ?? (outputKind == .wired ? routes.first(where: { $0.kind == .wired }) : nil)
        {
            return matched.id
        }
        let id = AudioRouteTarget.output(output.uid).id
        if !routes.contains(where: { $0.id == id }) {
            routes.append(AudioRoute(id: id, kind: outputKind, name: output.name))
        }
        return id
    }
}

enum SpeakerRequestAction: Equatable, Sendable {
    case keep
    case apply
    case drop
}

enum SpeakerRequestRule {
    static func afterRouteChange(
        _ reason: AVAudioSession.RouteChangeReason?, requested: Bool, configured: Bool,
        onSpeaker: Bool
    ) -> SpeakerRequestAction {
        guard requested else {
            return .keep
        }
        switch reason {
        case .newDeviceAvailable:
            return .drop
        case .categoryChange, .wakeFromSleep:
            return afterActivation(
                requested: requested, configured: configured, onSpeaker: onSpeaker)
        default:
            return .keep
        }
    }

    static func afterActivation(requested: Bool, configured: Bool, onSpeaker: Bool)
        -> SpeakerRequestAction
    {
        requested && configured && !onSpeaker ? .apply : .keep
    }
}
