import HailCoreFFI
import UIKit

@MainActor
enum AppInfo {
    static var coreVersion: String { HailCoreFFI.coreVersion() }
    static var systemVersion: String { UIDevice.current.systemVersion }
}
