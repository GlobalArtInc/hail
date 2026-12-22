import HailModel
import SwiftUI

struct RecentsTab: View {
    let context: MainContext
    let active: Bool
    @State private var model: RecentsModel
    @State private var contact: ContactPerson?
    @State private var placer = CallPlacer()
    @Environment(\.scenePhase) private var scenePhase

    init(context: MainContext, active: Bool) {
        self.context = context
        self.active = active
        _model = State(
            initialValue: RecentsModel(
                lookup: context.lookup, filter: RecentsLaunch.initialFilter))
    }

    private var visible: Bool {
        active && scenePhase == .active && !context.settingsShown && contact == nil
    }

    private var sections: [HistorySection] {
        HistoryRows.sections(
            entries: model.entries, filter: model.filter,
            format: HistoryFormat(calendar: .current, locale: .current, now: Date()))
    }

    var body: some View {
        VStack(spacing: 0) {
            MainHeader(accounts: context.state.accounts, openSettings: context.openSettings)
            LargeTitle(text: L10n.string("ios.tab.recents"))
            segments
            content
        }
        .background(Color(.surface))
        .task { await model.reload() }
        .onChange(of: context.state.history.rev) {
            Task { await model.reload() }
        }
        .onChange(of: visible, initial: true) {
            let value = visible
            Task { await model.setVisible(value) }
        }
        .navigationDestination(item: $contact) { person in
            ContactDetailView(
                context: context, person: person, backTitle: L10n.string("ios.tab.recents"))
        }
        .dialFailedAlert(placer)
        .alert(
            L10n.string("ios.error.command_failed.title"), isPresented: $model.commandFailed
        ) {
            Button(L10n.string("ios.contact.dismiss"), role: .cancel) {}
        } message: {
            Text(L10n.string("ios.error.command_failed.body"))
        }
    }

    @ViewBuilder
    private var content: some View {
        let sections = sections
        switch model.phase {
        case .loading:
            ProgressView()
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .accessibilityLabel(L10n.string("ios.recents.loading"))
        case .failed:
            EmptyState(
                icon: .alert, tint: Color(.danger), soft: Color(.dangerSoft),
                title: L10n.string("ios.recents.error.title"),
                message: L10n.string("ios.recents.error.body"),
                actionTitle: L10n.string("ios.recents.retry")
            ) {
                Task { await model.retry() }
            }
        case .loaded:
            if sections.isEmpty && !model.hasMore {
                emptyState
            } else {
                list(sections)
            }
        }
    }

    @ViewBuilder
    private var emptyState: some View {
        switch model.filter {
        case .all:
            EmptyState(
                icon: .clock,
                title: L10n.string("ios.recents.empty.title"),
                message: L10n.string("ios.recents.empty.body"),
                actionTitle: L10n.string("ios.recents.empty.action")
            ) {
                context.select(.keypad)
            }
        case .missed:
            EmptyState(
                icon: .clock,
                title: L10n.string("ios.recents.missed.title"),
                message: L10n.string("ios.recents.missed.body"))
        }
    }

    private func list(_ sections: [HistorySection]) -> some View {
        let lastId = sections.last?.rows.last?.id
        let rowCount = sections.reduce(0) { $0 + $1.rows.count }
        return List {
            ForEach(items(sections)) { item in
                switch item {
                case .heading(let heading, _):
                    self.heading(heading)
                        .plainRow()
                case .row(let row):
                    rowView(row)
                        .onAppear {
                            if row.id == lastId {
                                Task { await model.loadMore() }
                            }
                        }
                }
            }
            footer
        }
        .listStyle(.plain)
        .environment(\.defaultMinListRowHeight, 0)
        .scrollContentBackground(.hidden)
        .task(id: FillKey(filter: model.filter, count: model.entries.count, more: model.hasMore)) {
            if model.needsFilling(visibleRows: rowCount) {
                await model.loadMore()
            }
        }
    }

    private enum ListItem: Identifiable {
        case heading(HistoryHeading, Date)
        case row(HistoryRow)

        var id: String {
            switch self {
            case .heading(_, let day): "day-\(day.timeIntervalSince1970)"
            case .row(let row): "row-\(row.id)"
            }
        }
    }

    private func items(_ sections: [HistorySection]) -> [ListItem] {
        sections.flatMap { section in
            [ListItem.heading(section.heading, section.id)] + section.rows.map(ListItem.row)
        }
    }

    private struct FillKey: Hashable {
        let filter: HistoryFilter
        let count: Int
        let more: Bool
    }

    @ViewBuilder
    private var footer: some View {
        if model.moreFailed || model.refreshFailed {
            VStack(spacing: 0) {
                Text(
                    L10n.string(
                        model.refreshFailed
                            ? "ios.recents.refresh_failed" : "ios.recents.more_failed")
                )
                .hailSecondary()
                .multilineTextAlignment(.center)
                Button(L10n.string("ios.recents.retry")) {
                    Task {
                        if model.refreshFailed {
                            await model.reload()
                        } else {
                            await model.retryMore()
                        }
                    }
                }
                .buttonStyle(LinkButtonStyle())
            }
            .frame(maxWidth: .infinity)
            .plainRow()
        } else if model.loadingMore {
            ProgressView()
                .frame(maxWidth: .infinity, minHeight: 56)
                .plainRow()
        }
    }

    private func heading(_ heading: HistoryHeading) -> some View {
        let text: String
        switch heading {
        case .today: text = L10n.string("ios.recents.section.today")
        case .yesterday: text = L10n.string("ios.recents.section.yesterday")
        case .date(let value): text = value
        }
        return Text(text)
            .hailFont(14, weight: .semibold)
            .foregroundStyle(Color(.text2))
            .textCase(nil)
            .padding(.horizontal, 16)
            .padding(.top, 12)
            .padding(.bottom, 4)
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityAddTraits(.isHeader)
    }

    private func rowView(_ row: HistoryRow) -> some View {
        let callBack = CallBack.resolve(accountId: row.accountId, accounts: context.state.accounts)
        return RecentsRowView(
            row: row, callBack: callBack,
            call: {
                if case .ready(let account) = callBack {
                    placer.place(
                        using: context.callActions, accountId: account.id,
                        target: row.peer.dialTarget)
                }
            },
            details: { contact = row.contact }
        )
        .plainRow()
        .swipeActions(edge: .trailing, allowsFullSwipe: true) {
            Button(role: .destructive) {
                Task { await model.delete(ids: row.ids) }
            } label: {
                Text(L10n.string("ios.recents.delete"))
            }
        }
    }

    private var segments: some View {
        HStack(spacing: 0) {
            ForEach(HistoryFilter.allCases, id: \.self) { item in
                let selected = model.filter == item
                Button {
                    model.filter = item
                } label: {
                    Text(L10n.string(item.titleKey))
                        .hailFont(15, weight: selected ? .semibold : .regular)
                        .foregroundStyle(selected ? Color(.text) : Color(.text2))
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .background {
                            if selected {
                                RoundedRectangle(cornerRadius: 8)
                                    .fill(Color(.surface))
                                    .shadow(color: .black.opacity(0.15), radius: 1, y: 1)
                            }
                        }
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
        .padding(2)
        .background(Color(.surface2), in: RoundedRectangle(cornerRadius: 10))
        .padding(.horizontal, 16)
        .padding(.bottom, 8)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L10n.string("ios.recents.filter"))
    }
}

extension HistoryFilter {
    fileprivate var titleKey: String {
        switch self {
        case .all: "ios.recents.filter.all"
        case .missed: "ios.recents.filter.missed"
        }
    }
}

extension View {
    fileprivate func plainRow() -> some View {
        listRowInsets(EdgeInsets())
            .listRowSeparator(.hidden)
            .listRowBackground(Color(.surface))
    }
}

enum RecentsLaunch {
    static var initialFilter: HistoryFilter {
        #if DEBUG
            MockArguments.value(of: "-HailMockRecentsFilter") == "missed" ? .missed : .all
        #else
            .all
        #endif
    }
}
