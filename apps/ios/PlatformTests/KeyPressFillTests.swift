import Testing

struct KeyPressFillTests {
    @Test func snapsOnWhenPressed() {
        let fill = KeyPressFill(isHighlighted: true, reduceMotion: false)
        #expect(fill.opacity == 1)
        #expect(fill.fadeDuration == 0)
    }

    @Test func fadesOutAfterRelease() {
        let fill = KeyPressFill(isHighlighted: false, reduceMotion: false)
        #expect(fill.opacity == 0)
        #expect(fill.fadeDuration == 0.15)
    }

    @Test func neverFadesWithReduceMotion() {
        let released = KeyPressFill(isHighlighted: false, reduceMotion: true)
        #expect(released.opacity == 0)
        #expect(released.fadeDuration == 0)
    }
}
