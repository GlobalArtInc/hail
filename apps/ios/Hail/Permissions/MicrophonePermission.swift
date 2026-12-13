import AVFAudio
import Foundation
import HailModel
import Observation

@MainActor
protocol MicrophonePermissionProviding: AnyObject {
    var access: MicrophoneAccess { get }
    func request() async -> MicrophoneAccess
}

@MainActor
final class SystemMicrophonePermission: MicrophonePermissionProviding {
    var access: MicrophoneAccess {
        switch AVAudioApplication.shared.recordPermission {
        case .granted: .granted
        case .denied: .denied
        default: .undetermined
        }
    }

    func request() async -> MicrophoneAccess {
        await AVAudioApplication.requestRecordPermission() ? .granted : .denied
    }
}

@MainActor
@Observable
final class MicrophonePermissionModel {
    private(set) var access: MicrophoneAccess
    private(set) var flow: MicrophoneFlow
    private(set) var requesting = false
    @ObservationIgnored private let provider: any MicrophonePermissionProviding

    init(provider: any MicrophonePermissionProviding, step: MicrophoneFlow.Step? = nil) {
        self.provider = provider
        access = provider.access
        flow = step.map { MicrophoneFlow(step: $0) } ?? MicrophoneFlow(access: provider.access)
    }

    static func live() -> MicrophonePermissionModel {
        #if DEBUG
            if let mock = PermissionLaunch.model(arguments: ProcessInfo.processInfo.arguments) {
                return mock
            }
        #endif
        return MicrophonePermissionModel(provider: SystemMicrophonePermission())
    }

    func refresh() {
        access = provider.access
        flow.accessChanged(access)
    }

    func request() async {
        guard !requesting else {
            return
        }
        requesting = true
        let answer = await provider.request()
        access = answer
        flow.answered(answer)
        requesting = false
    }

    func continueAfterDenied() {
        flow.continued()
    }
}
