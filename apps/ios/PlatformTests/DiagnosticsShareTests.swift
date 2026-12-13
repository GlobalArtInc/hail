import Foundation
import HailModel
import Testing
import UIKit
import os

struct FakeArchiver: DiagnosticsArchiver {
    let answer: @Sendable (URL) async throws(CoreFailure) -> String

    func exportDiagnostics(into directory: URL) async throws(CoreFailure) -> String {
        try await answer(directory)
    }

    static func writing(_ name: String = "hail-diagnostics-20261209-101500.tar") -> FakeArchiver {
        FakeArchiver { directory in
            FileManager.default.createFile(
                atPath: directory.appending(path: name).path(percentEncoded: false),
                contents: Data("bundle".utf8))
            return name
        }
    }
}

@MainActor
final class RecordingExporter: DiagnosticsExporting {
    var discarded: [URL] = []

    func export() async throws(CoreFailure) -> URL {
        throw CoreFailure.code(.unavailable)
    }

    func discard(_ url: URL) {
        discarded.append(url)
    }
}

@MainActor
struct DiagnosticsShareTests {
    private let root = FileManager.default.temporaryDirectory.appending(
        path: "hail-share-tests-\(UUID().uuidString)", directoryHint: .isDirectory)

    private func entries() throws -> [String] {
        try FileManager.default.contentsOfDirectory(atPath: root.path(percentEncoded: false))
            .sorted()
    }

    private func prepare() throws {
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }

    private func cleanUp() {
        try? FileManager.default.removeItem(at: root)
    }

    @Test func anExportedFileLivesInItsOwnDirectoryUntilDiscarded() async throws {
        try prepare()
        defer { cleanUp() }
        let share = DiagnosticsShare(archiver: FakeArchiver.writing(), root: root)
        let file = try await share.export()
        let directory = file.deletingLastPathComponent()
        #expect(directory.lastPathComponent.hasPrefix(DiagnosticsShare.directoryPrefix))
        #expect(try entries() == [directory.lastPathComponent])
        #expect(FileManager.default.fileExists(atPath: file.path(percentEncoded: false)))
        share.discard(file)
        #expect(try entries().isEmpty)
    }

    @Test func aFailedOrMisnamedExportLeavesNothingBehind() async throws {
        try prepare()
        defer { cleanUp() }
        let failing = DiagnosticsShare(
            archiver: FakeArchiver { _ throws(CoreFailure) in throw CoreFailure.code(.failed) },
            root: root)
        await #expect(throws: CoreFailure.code(.failed)) { try await failing.export() }
        let misnamed = DiagnosticsShare(
            archiver: FakeArchiver.writing("notes.txt"), root: root)
        await #expect(throws: CoreFailure.invalidResponse) { try await misnamed.export() }
        #expect(try entries().isEmpty)
        #expect(!DiagnosticsShare.acceptable("hail-diagnostics-1/2.tar"))
        #expect(DiagnosticsShare.acceptable("hail-diagnostics-20261209-101500-2.tar"))
    }

    @Test func theSweepRemovesLeftoversButNotAnExportTheCoreIsStillWriting() async throws {
        try prepare()
        defer { cleanUp() }
        let stale = root.appending(path: DiagnosticsShare.directoryPrefix + "stale")
        let other = root.appending(path: "other")
        try FileManager.default.createDirectory(at: stale, withIntermediateDirectories: false)
        try FileManager.default.createDirectory(at: other, withIntermediateDirectories: false)
        let (entered, enteredSink) = AsyncStream.makeStream(of: URL.self)
        let (release, releaseSink) = AsyncStream.makeStream(of: Void.self)
        let calls = OSAllocatedUnfairLock(initialState: 0)
        let written = FakeArchiver.writing()
        let share = DiagnosticsShare(
            archiver: FakeArchiver { directory throws(CoreFailure) in
                let call = calls.withLock { count in
                    count += 1
                    return count
                }
                if call == 1 {
                    enteredSink.yield(directory)
                    for await _ in release {
                        break
                    }
                }
                return try await written.exportDiagnostics(into: directory)
            }, root: root)
        let first = Task { try await share.export() }
        var running: URL?
        for await directory in entered {
            running = directory
            break
        }
        let second = try await share.export()
        let firstDirectory = try #require(running).lastPathComponent
        let secondDirectory = second.deletingLastPathComponent().lastPathComponent
        #expect(try entries() == [firstDirectory, secondDirectory, "other"].sorted())
        releaseSink.yield()
        let firstFile = try await first.value
        #expect(FileManager.default.fileExists(atPath: firstFile.path(percentEncoded: false)))
        share.discard(firstFile)
        share.discard(second)
        #expect(try entries() == ["other"])
    }

    @Test func anExportCancelledWhileTheCoreWritesLeavesNothingBehind() async throws {
        try prepare()
        defer { cleanUp() }
        let (entered, enteredSink) = AsyncStream.makeStream(of: Void.self)
        let (release, releaseSink) = AsyncStream.makeStream(of: Void.self)
        let written = FakeArchiver.writing()
        let share = DiagnosticsShare(
            archiver: FakeArchiver { directory throws(CoreFailure) in
                enteredSink.yield()
                for await _ in release {
                    break
                }
                return try await written.exportDiagnostics(into: directory)
            }, root: root)
        let export = Task { try await share.export() }
        for await _ in entered {
            break
        }
        export.cancel()
        releaseSink.yield()
        await #expect(throws: CoreFailure.code(.cancelled)) { try await export.value }
        #expect(try entries().isEmpty)
    }

    @Test func theSheetDiscardsItsFileOnceHoweverItCloses() async throws {
        let exporter = RecordingExporter()
        let coordinator = DiagnosticsSharePresenter.Coordinator()
        let (results, resultSink) = AsyncStream.makeStream(
            of: DiagnosticsSharePresenter.Result.self)
        coordinator.finished = { resultSink.yield($0) }
        let left = root.appending(path: "left.tar")
        let refused = root.appending(path: "refused.tar")

        coordinator.begin(left, exporter: exporter)
        coordinator.close()
        coordinator.close()
        coordinator.present(refused, exporter: exporter, from: UIViewController())

        #expect(exporter.discarded == [left, refused])
        var seen: [DiagnosticsSharePresenter.Result] = []
        for await result in results {
            seen.append(result)
            if seen.count == 2 {
                break
            }
        }
        #expect(seen == [.cancelled, .failed])
    }

    @Test func aHostedShareKeepsItsFileUntilTheSheetCompletesEvenWithoutItsView() {
        let exporter = RecordingExporter()
        let file = root.appending(path: "hosted.tar")
        var seen: [DiagnosticsSharePresenter.Result] = []
        let orphan = DiagnosticsShareSession(file: file, exporter: exporter) { seen.append($0) }
        orphan.detach()
        #expect(exporter.discarded.isEmpty)
        orphan.complete(.cancelled)
        orphan.complete(.completed)
        #expect(exporter.discarded == [file])
        #expect(seen.isEmpty)
        let attached = DiagnosticsShareSession(file: file, exporter: exporter) { seen.append($0) }
        attached.complete(.completed)
        #expect(seen == [.completed])
    }
}
