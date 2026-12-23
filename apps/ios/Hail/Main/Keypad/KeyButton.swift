import HailModel
import SwiftUI

struct KeyButton: View {
    private static let holdDuration: Duration = .milliseconds(400)

    let key: KeypadKey
    let side: Double
    let onTap: () -> Void
    let onAlternate: () -> Void
    @Environment(\.keyTones) private var keyTones
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @GestureState private var isPressed = false
    @State private var pressing = false
    @State private var highlighted = false
    @State private var holdTask: Task<Void, Never>?
    @State private var alternateFired = false

    var body: some View {
        face
            .gesture(press)
            .sensoryFeedback(.impact(weight: .light), trigger: pressing) { old, new in
                !old && new
            }
            .onChange(of: isPressed) {
                if !isPressed && pressing {
                    endPress()
                }
            }
            .onDisappear {
                endPress()
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(key.digit)
            .accessibilityAddTraits(.isButton)
            .accessibilityAction(.default, onTap)
    }

    private var press: some Gesture {
        DragGesture(minimumDistance: 0)
            .updating($isPressed) { _, state, _ in
                state = true
            }
            .onChanged { value in
                if !pressing {
                    pressing = true
                    playTone()
                    beginPress()
                }
                let inside = bounds.contains(value.location)
                if highlighted != inside {
                    highlighted = inside
                }
                if !inside {
                    holdTask?.cancel()
                    holdTask = nil
                }
            }
            .onEnded { value in
                let held = alternateFired
                endPress()
                if !held && bounds.contains(value.location) {
                    onTap()
                }
            }
    }

    private var bounds: CGRect {
        CGRect(x: 0, y: 0, width: side, height: side)
    }

    private func endPress() {
        pressing = false
        highlighted = false
        alternateFired = false
        holdTask?.cancel()
        holdTask = nil
    }

    private func playTone() {
        if let tone = key.digit.first {
            keyTones.play(tone)
        }
    }

    private func beginPress() {
        alternateFired = false
        guard key.altSymbol != nil else {
            return
        }
        holdTask = Task {
            do {
                try await Task.sleep(for: Self.holdDuration)
            } catch {
                return
            }
            alternateFired = true
            holdTask = nil
            onAlternate()
        }
    }

    private var fill: KeyPressFill {
        KeyPressFill(isHighlighted: highlighted, reduceMotion: reduceMotion)
    }

    private var face: some View {
        VStack(spacing: 0) {
            Text(key.digit)
                .font(.system(size: min(34, side * 0.47), weight: .regular, design: .rounded))
                .foregroundStyle(Color(.text))
            Text(key.letters)
                .font(.system(size: min(11, side * 0.17), weight: .semibold))
                .tracking(1.5)
                .foregroundStyle(Color(.text2))
                .frame(minHeight: 13)
        }
        .frame(width: side, height: side)
        .background {
            Circle()
                .fill(Color(.pressed))
                .opacity(fill.opacity)
                .animation(
                    fill.fadeDuration > 0 ? .easeOut(duration: fill.fadeDuration) : nil,
                    value: fill)
        }
        .background(Color(.surface2), in: Circle())
        .contentShape(Circle())
    }
}
