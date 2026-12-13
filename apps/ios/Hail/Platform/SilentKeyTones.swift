@MainActor
final class SilentKeyTones: KeyTones {
    nonisolated init() {}

    func play(_ key: Character) {}
}
