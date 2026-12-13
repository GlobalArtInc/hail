import HailModel
import SwiftUI

struct DiagnosticsExportButton: View {
    private struct SharedFile: Equatable {
        let url: URL
        let size: String
    }

    private enum Outcome: Equatable {
        case saved(name: String, size: String)
        case notSaved
        case failed
    }

    @Environment(\.diagnostics) private var diagnostics
    @State private var request: UUID?
    @State private var shared: SharedFile?
    @State private var outcome: Outcome?

    init() {}

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Button(action: start) {
                if request != nil {
                    HStack(spacing: 8) {
                        ProgressView()
                        Text(L10n.string("ios.diagnostics.exporting"))
                    }
                } else {
                    Text(L10n.string("ios.settings.diagnostics.export"))
                }
            }
            .buttonStyle(SecondaryButtonStyle())
            .disabled(request != nil || shared != nil)
            feedback
        }
        .background {
            DiagnosticsSharePresenter(file: shared?.url, exporter: diagnostics, finished: finish)
                .accessibilityHidden(true)
        }
        .task(id: request) {
            guard let current = request else {
                return
            }
            await export(current)
        }
    }

    @ViewBuilder
    private var feedback: some View {
        switch outcome {
        case .saved(let name, let size):
            Text(L10n.format("ios.diagnostics.saved", name, size))
                .hailSecondary()
        case .notSaved:
            Text(L10n.string("ios.diagnostics.not_saved"))
                .hailSecondary()
        case .failed:
            Banner(kind: .error, title: L10n.string("ios.diagnostics.failed.title")) {
                Text(L10n.string("ios.diagnostics.failed.body"))
            }
        case nil:
            EmptyView()
        }
    }

    private func start() {
        guard request == nil, shared == nil else {
            return
        }
        outcome = nil
        request = UUID()
    }

    private func export(_ current: UUID) async {
        let url: URL
        do {
            url = try await diagnostics.export()
        } catch {
            if request == current {
                request = nil
                outcome = error == .code(.cancelled) ? nil : .failed
            }
            return
        }
        guard !Task.isCancelled, request == current else {
            diagnostics.discard(url)
            return
        }
        request = nil
        shared = SharedFile(url: url, size: Self.size(of: url))
    }

    private func finish(_ result: DiagnosticsSharePresenter.Result) {
        guard let file = shared else {
            return
        }
        shared = nil
        switch result {
        case .completed:
            outcome = .saved(name: file.url.lastPathComponent, size: file.size)
        case .cancelled:
            outcome = .notSaved
        case .failed:
            outcome = .failed
        }
    }

    private static func size(of url: URL) -> String {
        let bytes = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
        return ByteCountFormatter.string(fromByteCount: Int64(bytes), countStyle: .file)
    }
}
