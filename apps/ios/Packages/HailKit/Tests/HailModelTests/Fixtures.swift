import Foundation

@testable import HailModel

enum Fixtures {
    static let directory: URL = {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<7 {
            url.deleteLastPathComponent()
        }
        return url.appending(
            path: "crates/hail-client/tests/fixtures/wire", directoryHint: .isDirectory)
    }()

    static func names() throws -> [String] {
        try FileManager.default.contentsOfDirectory(atPath: directory.path)
            .filter { $0.hasSuffix(".json") }
            .sorted()
    }

    static func data(_ name: String) throws -> Data {
        try Data(contentsOf: directory.appending(path: name))
    }

    static func json(_ name: String) throws -> JSONValue {
        try JSONDecoder().decode(JSONValue.self, from: data(name))
    }

    static func message(_ name: String) throws -> Message {
        try JSONDecoder().decode(Message.self, from: data(name))
    }

    static func state(_ name: String) throws -> WireState {
        guard case .snapshot(_, let state) = try message(name) else {
            throw FixtureError.notASnapshot(name)
        }
        return state
    }

    static func rebased(_ name: String, rev: UInt64) throws -> Message {
        switch try message(name) {
        case .snapshot(_, let state): .snapshot(rev: rev, state: state)
        case .slice(_, let slice): .slice(rev: rev, slice: slice)
        case .notice(_, let notice): .notice(rev: rev, notice: notice)
        }
    }
}

enum FixtureError: Error {
    case notASnapshot(String)
    case unclassified(String)
}
