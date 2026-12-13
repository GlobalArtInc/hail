import HailModel
import SwiftUI

struct DialKey: Identifiable {
    let digit: String
    let letters: String

    var id: String { digit }

    static let all: [DialKey] = [
        DialKey(digit: "1", letters: ""), DialKey(digit: "2", letters: "ABC"),
        DialKey(digit: "3", letters: "DEF"), DialKey(digit: "4", letters: "GHI"),
        DialKey(digit: "5", letters: "JKL"), DialKey(digit: "6", letters: "MNO"),
        DialKey(digit: "7", letters: "PQRS"), DialKey(digit: "8", letters: "TUV"),
        DialKey(digit: "9", letters: "WXYZ"), DialKey(digit: "*", letters: ""),
        DialKey(digit: "0", letters: "+"), DialKey(digit: "#", letters: ""),
    ]
}

struct DialKeys: View {
    let press: (String) -> Void
    @Environment(\.keyTones) private var keyTones

    var body: some View {
        Grid(horizontalSpacing: 32, verticalSpacing: 10) {
            ForEach(0..<4, id: \.self) { row in
                GridRow {
                    ForEach(DialKey.all[(row * 3)..<(row * 3 + 3)]) { key in
                        keyButton(key)
                    }
                }
            }
        }
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
    }

    private func keyButton(_ key: DialKey) -> some View {
        Button {
            press(key.digit)
        } label: {
            VStack(spacing: 0) {
                Text(key.digit)
                    .font(.system(size: 28))
                    .foregroundStyle(Color(.text))
                Text(key.letters)
                    .font(.system(size: 14))
                    .foregroundStyle(Color(.text2))
                    .frame(minHeight: 16)
            }
            .frame(width: 64, height: 64)
            .background(Color(.surface2), in: Circle())
            .contentShape(Circle())
        }
        .buttonStyle(
            DialKeyStyle {
                if let tone = key.digit.first {
                    keyTones.play(tone)
                }
            }
        )
        .accessibilityLabel(key.digit)
    }
}

private struct DialKeyStyle: ButtonStyle {
    let touchDown: () -> Void

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.7 : 1)
            .onChange(of: configuration.isPressed) {
                if configuration.isPressed {
                    touchDown()
                }
            }
    }
}

enum SentDigits {
    static func spaced(_ digits: String) -> String {
        digits.map(String.init).joined(separator: " ")
    }
}

struct KeypadPanel: View {
    let context: CallContext
    let call: WireCall

    var body: some View {
        let party = context.party(call)
        CallScrollPage { bottom in
            VStack(spacing: 0) {
                CallHeaderBar(
                    title: context.lineTitle(call),
                    leading: (
                        L10n.string("ios.calls.minimise"), { context.presenter.minimised = true }
                    ),
                    trailing: (
                        L10n.string("ios.calls.more"), .more, { context.presenter.panel = .more }
                    ))
                Text(L10n.format("ios.calls.keypad.with", party.title, context.statusText(call)))
                    .hailBody()
                    .monospacedDigit()
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 24)
                    .padding(.top, 12)
                sentBlock(call)
                DialKeys { digit in
                    context.presenter.sendDigit(call, digit: digit)
                }
                HStack {
                    Button(L10n.string("ios.calls.keypad.hide")) {
                        context.presenter.panel = nil
                    }
                    .hailFont(15, weight: .medium)
                    .foregroundStyle(Color(.accent))
                    .frame(minHeight: 44)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    CallEndButton(context: context, call: call)
                    Color.clear.frame(maxWidth: .infinity, minHeight: 1)
                }
                .padding(.horizontal, 24)
                .padding(.top, 24)
                .padding(.bottom, bottom)
            }
        }
    }
}

extension KeypadPanel {
    fileprivate func sentBlock(_ call: WireCall) -> some View {
        VStack(spacing: 0) {
            Spacer(minLength: 8)
            Text(L10n.string("ios.calls.keypad.sent"))
                .hailSecondary()
                .accessibilityHidden(true)
            Text(SentDigits.spaced(context.presenter.sentDigits[call.id] ?? ""))
                .font(.system(size: 34, weight: .medium))
                .monospacedDigit()
                .lineLimit(1)
                .minimumScaleFactor(0.5)
                .frame(minHeight: 43)
                .padding(.horizontal, 24)
                .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
                .accessibilityLabel(L10n.string("ios.calls.keypad.sent"))
                .accessibilityValue(context.presenter.sentDigits[call.id] ?? "")
            Spacer(minLength: 8)
        }
        .frame(maxHeight: .infinity)
    }
}

struct AddCallPanel: View {
    let context: CallContext
    let call: WireCall

    @State private var digits = ""
    @State private var matches: [CallMatch] = []
    @State private var unavailable = false

    var body: some View {
        CallScrollPage { bottom in
            VStack(spacing: 0) {
                header
                heldNotice
                numberField
                suggestions
                DialKeys { digit in
                    if digits.count < KeypadLimits.maxDigits {
                        digits += digit
                    }
                }
                .padding(.top, 8)
                Spacer(minLength: 12)
                Button {
                    dial(digits)
                } label: {
                    IconView(.phone, size: 28)
                        .foregroundStyle(digits.isEmpty ? Color(.textDisabled) : Color.white)
                        .frame(width: 64, height: 64)
                        .background(
                            digits.isEmpty ? Color(.surface2) : Color(.successSolid), in: Circle())
                }
                .disabled(digits.isEmpty)
                .accessibilityLabel(L10n.string("ios.keypad.call"))
                .padding(.bottom, bottom + 8)
            }
        }
        .task(id: digits) {
            await refresh()
        }
        #if DEBUG
            .onAppear {
                if let seed = context.presenter.options.dialText {
                    digits = seed
                }
            }
        #endif
    }

    private var header: some View {
        ZStack {
            Text(L10n.string("ios.calls.add.title"))
                .hailFont(17, weight: .semibold)
                .lineLimit(1)
                .padding(.horizontal, 96)
                .accessibilityAddTraits(.isHeader)
            Button(L10n.string("ios.common.cancel")) {
                context.presenter.panel = nil
            }
            .hailFont(15)
            .foregroundStyle(Color(.accent))
            .frame(minHeight: 44)
            .padding(.horizontal, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 8)
        .frame(minHeight: 44)
    }

    private var heldNotice: some View {
        let party = context.party(call)
        return HStack(spacing: 8) {
            CallGlyphView(.pause, size: 16)
                .foregroundStyle(Color(.warning))
            (Text(party.title).fontWeight(.semibold)
                + Text(verbatim: " ")
                + Text(L10n.string("ios.calls.add.on_hold")).foregroundStyle(Color(.text2)))
                .hailFont(15, lineHeight: 1.3)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .frame(minHeight: 44)
        .background(Color(.warningSoft), in: RoundedRectangle(cornerRadius: 12))
        .padding(.horizontal, 12)
        .padding(.top, 4)
        .accessibilityElement(children: .combine)
    }

    private var numberField: some View {
        HStack(spacing: 0) {
            Text(digits.isEmpty ? L10n.string("ios.calls.add.placeholder") : digits)
                .font(.system(size: 34, weight: .medium))
                .monospacedDigit()
                .foregroundStyle(digits.isEmpty ? Color(.text2) : Color(.text))
                .lineLimit(1)
                .minimumScaleFactor(0.5)
                .frame(maxWidth: .infinity)
                .accessibilityLabel(L10n.string("ios.keypad.number"))
                .accessibilityValue(digits)
            if digits.isEmpty {
                Color.clear.frame(width: 44, height: 44)
            } else {
                Button {
                    digits = String(digits.dropLast())
                } label: {
                    IconView(.backspace)
                        .foregroundStyle(Color(.text2))
                        .frame(width: 44, height: 44)
                }
                .accessibilityLabel(L10n.string("ios.keypad.delete"))
                .simultaneousGesture(
                    LongPressGesture(minimumDuration: 0.5).onEnded { _ in digits = "" })
            }
        }
        .frame(minHeight: 56)
        .padding(.leading, 52)
        .padding(.trailing, 8)
        .padding(.top, 12)
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
    }

    private var suggestions: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !matches.isEmpty {
                Text(L10n.string("ios.calls.add.matches"))
                    .hailFont(14, weight: .semibold)
                    .foregroundStyle(Color(.text2))
                    .accessibilityAddTraits(.isHeader)
                ForEach(matches.prefix(2)) { match in
                    Button {
                        dial(match.number)
                    } label: {
                        MatchRow(match: match, trailing: true)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(L10n.format("ios.calls.call_name", match.name))
                }
            } else if unavailable {
                Text(L10n.string("ios.calls.add.unavailable"))
                    .hailSecondary()
            } else if !digits.isEmpty {
                Text(L10n.string("ios.calls.add.no_matches"))
                    .hailSecondary()
            }
        }
        .frame(maxWidth: .infinity, minHeight: 76, alignment: .topLeading)
        .padding(.horizontal, 16)
    }

    private func dial(_ target: String) {
        guard !target.isEmpty else {
            return
        }
        context.presenter.dial(accountId: call.accountId, target: target)
        context.presenter.panel = nil
    }

    private func refresh() async {
        unavailable = false
        guard !digits.isEmpty else {
            matches = []
            return
        }
        do {
            try await Task.sleep(for: .milliseconds(250))
            matches = try await context.presenter.search(digits)
        } catch is CancellationError {
            return
        } catch {
            matches = []
            unavailable = true
        }
    }
}

enum KeypadLimits {
    static let maxDigits = 32
}

struct MatchRow: View {
    let match: CallMatch
    var trailing = false
    var selected = false

    var body: some View {
        HStack(spacing: 12) {
            CallAvatar(initials: match.party.initials, size: trailing ? 36 : 40)
            VStack(alignment: .leading, spacing: 0) {
                Text(match.name)
                    .hailFont(15, weight: selected ? .semibold : .medium)
                Text(match.detail)
                    .hailSecondary()
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if trailing {
                IconView(.phone, size: 20)
                    .foregroundStyle(Color(.success))
            } else if selected {
                IconView(.check, size: 20)
                    .foregroundStyle(Color(.accent))
            }
        }
        .frame(minHeight: trailing ? 52 : 56)
        .contentShape(Rectangle())
    }
}
