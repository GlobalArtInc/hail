import Foundation
import HailModel
import os

protocol DiagnosticsArchiver: Sendable {
    func exportDiagnostics(into directory: URL) async throws(CoreFailure) -> String
}

extension RustBackend: DiagnosticsArchiver {}

@MainActor
final class DiagnosticsShare: DiagnosticsExporting {
    static let directoryPrefix = "hail-export-"
    static let filePrefix = "hail-diagnostics-"
    static let fileExtension = ".tar"

    private static let maxNameBytes = 128
    private static let logger = Logger(subsystem: CoreLog.subsystem, category: "diagnostics")

    private let archiver: any DiagnosticsArchiver
    private let root: URL
    private var exported: [URL: URL] = [:]
    private var running: Set<String> = []

    init(archiver: any DiagnosticsArchiver, root: URL = FileManager.default.temporaryDirectory) {
        self.archiver = archiver
        self.root = root
    }

    func export() async throws(CoreFailure) -> URL {
        sweep()
        let directory = root.appending(
            path: Self.directoryPrefix + UUID().uuidString, directoryHint: .isDirectory)
        do {
            try FileManager.default.createDirectory(
                at: directory, withIntermediateDirectories: false)
        } catch {
            Self.logger.error(
                "the diagnostics directory could not be created: \(Self.reason(error), privacy: .public)"
            )
            throw CoreFailure.code(.failed)
        }
        let name: String
        running.insert(directory.lastPathComponent)
        do {
            name = try await archiver.exportDiagnostics(into: directory)
        } catch {
            running.remove(directory.lastPathComponent)
            remove(directory)
            throw error
        }
        running.remove(directory.lastPathComponent)
        guard Self.acceptable(name) else {
            remove(directory)
            Self.logger.error("the core named the diagnostics file unexpectedly")
            throw CoreFailure.invalidResponse
        }
        guard !Task.isCancelled else {
            remove(directory)
            throw CoreFailure.code(.cancelled)
        }
        let file = directory.appending(path: name, directoryHint: .notDirectory)
        exported[file] = directory
        return file
    }

    func discard(_ url: URL) {
        guard let directory = exported.removeValue(forKey: url) else {
            Self.logger.error("a diagnostics file that this app did not export was not removed")
            return
        }
        remove(directory)
    }

    static func acceptable(_ name: String) -> Bool {
        name.hasPrefix(filePrefix) && name.hasSuffix(fileExtension)
            && name.utf8.count <= maxNameBytes
            && name.unicodeScalars.allSatisfy { scalar in
                scalar.isASCII
                    && (CharacterSet.alphanumerics.contains(scalar)
                        || "-.".unicodeScalars.contains(scalar))
            }
            && !name.contains("..")
    }

    private func sweep() {
        let manager = FileManager.default
        let entries: [URL]
        do {
            entries = try manager.contentsOfDirectory(
                at: root, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])
        } catch {
            Self.logger.error(
                "the temporary directory could not be listed: \(Self.reason(error), privacy: .public)"
            )
            return
        }
        let live = Set(exported.values.map(\.lastPathComponent)).union(running)
        for entry in entries
        where entry.lastPathComponent.hasPrefix(Self.directoryPrefix)
            && !live.contains(entry.lastPathComponent)
        {
            remove(entry)
        }
    }

    private func remove(_ directory: URL) {
        do {
            try FileManager.default.removeItem(at: directory)
        } catch {
            Self.logger.error(
                "a diagnostics directory was not removed: \(Self.reason(error), privacy: .public)")
        }
    }

    private static func reason(_ error: any Error) -> String {
        let reason = error as NSError
        return "\(reason.domain) \(reason.code)"
    }
}
