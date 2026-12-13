import HailModel
import SwiftUI
import UIKit

struct SheetChrome<Content: View>: View {
    let title: String
    var subtitle: String?
    let content: Content

    init(title: String, subtitle: String? = nil, @ViewBuilder content: () -> Content) {
        self.title = title
        self.subtitle = subtitle
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(title)
                .hailFont(20, weight: .semibold, lineHeight: 1.25)
                .accessibilityAddTraits(.isHeader)
                .padding(.bottom, subtitle == nil ? 12 : 4)
            if let subtitle {
                Text(subtitle)
                    .hailSecondary()
                    .padding(.bottom, 12)
            }
            content
        }
        .padding(.horizontal, 16)
        .padding(.top, 20)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(Color(.surface).ignoresSafeArea())
        .presentationBackground(Color(.surface))
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(16)
    }
}

struct MoreSheet: View {
    let presenter: CallPresenter
    let call: WireCall

    var body: some View {
        ScrollView {
            SheetChrome(title: L10n.string("ios.calls.more.title")) {
                VStack(spacing: 0) {
                    Button {
                        presenter.panel = .diagnostics
                    } label: {
                        row(
                            .glyph(.activity), L10n.string("ios.calls.diagnostics.title"),
                            chevron: true)
                    }
                    Divider().overlay(Color(.border))
                    Button {
                        UIPasteboard.general.string = CallParty(name: nil, peer: call.peer).number
                        presenter.panel = nil
                    } label: {
                        row(.glyph(.edit), L10n.string("ios.calls.more.copy"), chevron: false)
                    }
                }
                .buttonStyle(.plain)
                Button(L10n.string("ios.calls.close")) {
                    presenter.panel = nil
                }
                .buttonStyle(SecondaryButtonStyle())
                .padding(.top, 24)
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func row(_ symbol: CallSymbol, _ title: String, chevron: Bool) -> some View {
        HStack(spacing: 12) {
            CallSymbolView(symbol: symbol, size: 20)
                .foregroundStyle(Color(.accent))
            Text(title)
                .hailBody()
                .frame(maxWidth: .infinity, alignment: .leading)
            if chevron {
                IconView(.chevronRight, size: 16)
                    .foregroundStyle(Color(.text2))
            }
        }
        .padding(.horizontal, 4)
        .frame(minHeight: 48)
        .contentShape(Rectangle())
    }
}

struct AudioSheet: View {
    let presenter: CallPresenter
    @Environment(\.audioRoutes) private var routes

    var body: some View {
        let snapshot = routes.snapshot
        ScrollView {
            SheetChrome(
                title: L10n.string("ios.calls.audio.title"),
                subtitle: L10n.string("ios.calls.audio.body")
            ) {
                VStack(spacing: 0) {
                    ForEach(Array(snapshot.routes.enumerated()), id: \.element.id) { index, route in
                        if index > 0 {
                            Divider().overlay(Color(.border))
                        }
                        let chosen = route.id == snapshot.currentId
                        Button {
                            presenter.select(route: route, routes: routes)
                        } label: {
                            HStack(spacing: 12) {
                                CallSymbolView(
                                    symbol: CallControlsGrid.symbol(for: route.kind), size: 20
                                )
                                .foregroundStyle(Color(.accent))
                                VStack(alignment: .leading, spacing: 0) {
                                    Text(route.name)
                                        .hailBody()
                                        .fontWeight(chosen ? .semibold : .regular)
                                    if let detail = Self.detail(route.kind) {
                                        Text(detail).hailSecondary()
                                    }
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                                if chosen {
                                    IconView(.check, size: 20)
                                        .foregroundStyle(Color(.accent))
                                }
                            }
                            .padding(.horizontal, 4)
                            .frame(minHeight: 48)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(chosen ? .isSelected : [])
                    }
                }
                Button(L10n.string("ios.calls.done")) {
                    presenter.panel = nil
                }
                .buttonStyle(SecondaryButtonStyle())
                .padding(.top, 24)
            }
        }
        .presentationDetents([.medium, .large])
    }

    private static func detail(_ kind: AudioRouteKind) -> String? {
        switch kind {
        case .bluetooth: L10n.string("ios.calls.route.bluetooth")
        case .wired: L10n.string("ios.calls.route.wired")
        default: nil
        }
    }
}

struct TransferTarget: Equatable {
    let number: String
    let name: String?
}

struct TransferSheet: View {
    let presenter: CallPresenter
    let call: WireCall

    @State private var text = ""
    @State private var matches: [CallMatch] = []
    @State private var chosen: CallMatch?
    @State private var unavailable = false

    private var party: CallParty { CallParty(name: call.displayName, peer: call.peer) }

    private var target: TransferTarget? {
        if let chosen {
            return TransferTarget(number: chosen.number, name: chosen.name)
        }
        let typed = text.trimmingCharacters(in: .whitespaces)
        return typed.isEmpty ? nil : TransferTarget(number: typed, name: nil)
    }

    var body: some View {
        ScrollView {
            SheetChrome(
                title: L10n.format("ios.calls.transfer.title", party.title),
                subtitle: L10n.string("ios.calls.transfer.subtitle")
            ) {
                searchField
                results
                actions
            }
        }
        .presentationDetents([.large])
        .task(id: text) {
            await refresh()
        }
        #if DEBUG
            .onAppear {
                if let seed = presenter.options.dialText {
                    text = seed
                }
            }
        #endif
    }

    private var searchField: some View {
        HStack(spacing: 8) {
            IconView(.search, size: 20)
                .foregroundStyle(Color(.text2))
            TextField(L10n.string("ios.calls.transfer.search"), text: $text)
                .hailFont(16)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.search)
                .onChange(of: text) { chosen = nil }
        }
        .padding(.horizontal, 12)
        .frame(minHeight: 44)
        .background(Color(.surface2), in: RoundedRectangle(cornerRadius: 10))
        .padding(.bottom, 8)
    }

    @ViewBuilder
    private var results: some View {
        VStack(spacing: 0) {
            ForEach(Array(matches.enumerated()), id: \.element.id) { index, match in
                if index > 0 {
                    Divider().overlay(Color(.border))
                }
                let selected = chosen == match
                Button {
                    chosen = selected ? nil : match
                } label: {
                    MatchRow(match: match, selected: selected)
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
            if matches.isEmpty && unavailable {
                Text(L10n.string("ios.calls.transfer.unavailable"))
                    .hailSecondary()
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            if chosen == nil, !text.trimmingCharacters(in: .whitespaces).isEmpty {
                if !matches.isEmpty {
                    Divider().overlay(Color(.border))
                }
                HStack(spacing: 12) {
                    IconView(.phone, size: 20)
                        .foregroundStyle(Color(.success))
                    Text(
                        L10n.format(
                            "ios.calls.transfer.use_typed",
                            text.trimmingCharacters(in: .whitespaces))
                    )
                    .hailBody()
                    Spacer(minLength: 0)
                }
                .frame(minHeight: 48)
                .accessibilityElement(children: .combine)
            }
        }
    }

    private var actions: some View {
        VStack(spacing: 0) {
            Button(L10n.string("ios.calls.transfer.talk_first")) {
                if let target {
                    presenter.startConsult(call, target: target.number, name: target.name)
                    presenter.panel = nil
                }
            }
            .buttonStyle(PrimaryButtonStyle())
            .disabled(target == nil)
            Text(L10n.string("ios.calls.transfer.talk_first.hint"))
                .hailSecondary()
                .padding(.top, 4)
                .frame(maxWidth: .infinity)
            Button(L10n.string("ios.calls.transfer.now")) {
                if let target {
                    presenter.transferBlind(call, target: target.number, name: target.name)
                    presenter.panel = nil
                }
            }
            .buttonStyle(SecondaryButtonStyle())
            .disabled(target == nil)
            .padding(.top, 12)
            Text(L10n.string("ios.calls.transfer.now.hint"))
                .hailSecondary()
                .padding(.top, 4)
                .frame(maxWidth: .infinity)
        }
        .padding(.top, 24)
        .padding(.bottom, 16)
    }

    private func refresh() async {
        unavailable = false
        let query = text.trimmingCharacters(in: .whitespaces)
        guard !query.isEmpty else {
            matches = []
            return
        }
        do {
            try await Task.sleep(for: .milliseconds(250))
            matches = try await presenter.search(query)
            #if DEBUG
                if presenter.options.autoPick && chosen == nil {
                    chosen = matches.first
                }
            #endif
        } catch is CancellationError {
            return
        } catch {
            matches = []
            unavailable = true
        }
    }
}
