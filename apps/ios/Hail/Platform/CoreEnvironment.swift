import Foundation
import HailCoreFFI
import HailModel
import os

enum CoreEnvironment {
    typealias Trust = (caFiles: [String], loopbackHttp: Bool)

    static let fallbackVersion = "0.0.0"
    static let releaseTrust: Trust = ([], false)

    private static let maxVersionBytes = 32
    private static let protection = FileProtectionType.completeUntilFirstUserAuthentication
    private static let logger = Logger(subsystem: CoreLog.subsystem, category: "backend")

    static func settings() throws(CoreFailure) -> CoreSettings {
        let directory = try dataDirectory()
        return settings(directory: directory, trust: labTrust(), cacheDirectory: cachesDirectory())
    }

    static func settings(directory: URL, trust: Trust, cacheDirectory: URL? = nil) -> CoreSettings {
        CoreSettings(
            dataDir: directory.path(percentEncoded: false),
            appVersion: appVersion(),
            sipCaFiles: trust.caFiles,
            allowLoopbackHttp: trust.loopbackHttp,
            cacheDir: cacheDirectory?.path(percentEncoded: false)
        )
    }

    static func cachesDirectory() -> URL? {
        do {
            return try FileManager.default.url(
                for: .cachesDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
        } catch {
            let reason = error as NSError
            logger.error(
                "the caches directory is not available, pictures stay in memory: \(reason.domain, privacy: .public) \(reason.code, privacy: .public)"
            )
            return nil
        }
    }

    static func appVersion() -> String {
        let version =
            Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
        guard let version, usable(version) else {
            return fallbackVersion
        }
        return version
    }

    static func usable(_ version: String) -> Bool {
        !version.isEmpty
            && version.utf8.count <= maxVersionBytes
            && version.unicodeScalars.allSatisfy { scalar in
                scalar.isASCII
                    && (CharacterSet.alphanumerics.contains(scalar)
                        || "+-.".unicodeScalars.contains(scalar))
            }
    }

    static func dataDirectory() throws(CoreFailure) -> URL {
        let manager = FileManager.default
        do {
            let support = try manager.url(
                for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil,
                create: true)
            let directory = support.appending(path: "Hail", directoryHint: .isDirectory)
            let path = directory.path(percentEncoded: false)
            var isDirectory: ObjCBool = false
            if manager.fileExists(atPath: path, isDirectory: &isDirectory) {
                guard isDirectory.boolValue else {
                    logger.error("the core data path exists and is not a directory")
                    throw CoreFailure.code(.failed)
                }
                let current = try manager.attributesOfItem(atPath: path)[.protectionKey]
                if current as? FileProtectionType != protection {
                    try manager.setAttributes([.protectionKey: protection], ofItemAtPath: path)
                }
            } else {
                try manager.createDirectory(
                    at: directory, withIntermediateDirectories: true,
                    attributes: [.protectionKey: protection])
            }
            return directory
        } catch let failure as CoreFailure {
            throw failure
        } catch {
            let reason = error as NSError
            logger.error(
                "the core data directory could not be prepared: \(reason.domain, privacy: .public) \(reason.code, privacy: .public)"
            )
            throw CoreFailure.code(.failed)
        }
    }

    private static func labTrust() -> Trust {
        #if DEBUG
            guard let url = Bundle.main.url(forResource: "lab-ca", withExtension: "pem") else {
                return ([], true)
            }
            return ([url.path(percentEncoded: false)], true)
        #else
            return releaseTrust
        #endif
    }
}
