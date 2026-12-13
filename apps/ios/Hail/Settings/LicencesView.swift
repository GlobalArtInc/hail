import SwiftUI

struct LicencesView: View {
    private enum Phase {
        case loading
        case ready([String])
        case missing
    }

    @State private var phase = Phase.loading

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                switch phase {
                case .loading:
                    ProgressView()
                        .frame(maxWidth: .infinity)
                        .padding(.top, 32)
                case .ready(let chunks):
                    ForEach(Array(chunks.enumerated()), id: \.offset) { _, chunk in
                        Text(verbatim: chunk)
                            .font(.system(size: 14, design: .monospaced))
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                case .missing:
                    Callout(
                        kind: .error, title: L10n.string("ios.about.licences.missing.title"),
                        message: L10n.string("ios.about.licences.missing.body"))
                }
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 34)
        }
        .background(Color(.bg).ignoresSafeArea())
        .navigationTitle(L10n.string("ios.about.licences"))
        .navigationBarTitleDisplayMode(.inline)
        .task {
            phase = await Self.load()
        }
    }

    private static func load() async -> Phase {
        await Task.detached(priority: .userInitiated) { () -> Phase in
            guard
                let url = Bundle.main.url(
                    forResource: "THIRD_PARTY_LICENSES_IOS", withExtension: "md"),
                let text = try? String(contentsOf: url, encoding: .utf8)
            else {
                return .missing
            }
            return .ready(SettingsText.chunks(text))
        }.value
    }
}
