import XCTest

final class DirectoryKeyboardUITests: XCTestCase {
    private static let placeholder = "Search people and numbers"

    @MainActor
    private func launch() -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = [
            "-HailBackend", "mock", "-HailMockScenario", "directory", "-HailMockTab", "directory",
        ]
        app.launch()
        XCTAssertTrue(
            app.textFields[Self.placeholder].waitForExistence(timeout: 30),
            "the directory did not appear")
        return app
    }

    @MainActor
    private func raiseKeyboard(_ app: XCUIApplication, typing text: String? = nil) throws {
        let field = app.textFields[Self.placeholder]
        field.tap()
        guard app.keyboards.firstMatch.waitForExistence(timeout: 3) else {
            throw XCTSkip("hardware keyboard")
        }
        if let text {
            field.typeText(text)
        }
    }

    @MainActor
    private func tapEmptyArea(_ app: XCUIApplication) {
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.08, dy: 0.45)).tap()
    }

    @MainActor
    private func expectKeyboardGone(_ app: XCUIApplication, _ message: String) {
        let gone = NSPredicate(format: "exists == false")
        let result = XCTWaiter().wait(
            for: [XCTNSPredicateExpectation(predicate: gone, object: app.keyboards.firstMatch)],
            timeout: 3)
        XCTAssertEqual(result, .completed, message)
    }

    @MainActor
    private func expectShown(_ element: XCUIElement, _ message: String) {
        let shown = NSPredicate(format: "exists == true AND isHittable == true")
        let result = XCTWaiter().wait(
            for: [XCTNSPredicateExpectation(predicate: shown, object: element)], timeout: 10)
        XCTAssertEqual(result, .completed, message)
    }

    @MainActor
    private func assertTapOutsideDismisses(typing text: String?, marker: String) throws {
        let app = launch()
        try raiseKeyboard(app, typing: text)
        expectShown(app.staticTexts[marker].firstMatch, "\(marker) did not appear")
        tapEmptyArea(app)
        expectKeyboardGone(app, "a tap outside kept the keyboard in the \(marker) state")
    }

    @MainActor
    func testTapOutsideDismissesTheKeyboardWhenIdle() throws {
        try assertTapOutsideDismisses(typing: nil, marker: "Search the directory")
    }

    @MainActor
    func testTapOutsideDismissesTheKeyboardWhenNothingIsFound() throws {
        try assertTapOutsideDismisses(
            typing: "Zzzzqx", marker: "Nobody matches \u{201C}Zzzzqx\u{201D}")
    }

    @MainActor
    func testTapOutsideDismissesTheKeyboardWhenRateLimited() throws {
        try assertTapOutsideDismisses(typing: "rate", marker: "Too many searches")
    }

    @MainActor
    func testTapOutsideDismissesTheKeyboardWhenOffline() throws {
        try assertTapOutsideDismisses(typing: "down", marker: "Directory needs a connection")
    }

    @MainActor
    func testSearchKeyDismissesTheKeyboard() throws {
        let app = launch()
        try raiseKeyboard(app, typing: "Priya")
        expectShown(app.buttons["Call Priya Nair"], "the result did not appear")
        app.keyboards.buttons.matching(NSPredicate(format: "label ==[c] 'search'")).firstMatch.tap()
        expectKeyboardGone(app, "the Search key kept the keyboard")
        XCTAssertTrue(app.buttons["Call Priya Nair"].isHittable)
    }

    @MainActor
    func testDraggingTheResultsDismissesTheKeyboard() throws {
        let app = launch()
        try raiseKeyboard(app, typing: "ex")
        expectShown(app.buttons["Call Sofia Lindqvist"], "the results did not appear")
        let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.4))
        let to = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.9))
        from.press(forDuration: 0.05, thenDragTo: to, withVelocity: .slow, thenHoldForDuration: 0.2)
        expectKeyboardGone(app, "dragging the results kept the keyboard")
    }

    @MainActor
    func testCallButtonStillWorksWithTheKeyboardUp() throws {
        let app = launch()
        try raiseKeyboard(app, typing: "Priya")
        let call = app.buttons["Call Priya Nair"]
        expectShown(call, "the result did not appear")
        call.tap()
        XCTAssertTrue(
            app.buttons["End call"].waitForExistence(timeout: 5), "the call did not start")
    }

    @MainActor
    func testClearButtonStillWorksWithTheKeyboardUp() throws {
        let app = launch()
        try raiseKeyboard(app, typing: "Priya")
        let clear = app.buttons["Clear search"]
        expectShown(clear, "the clear button did not appear")
        clear.tap()
        let empty = NSPredicate(format: "exists == false")
        let result = XCTWaiter().wait(
            for: [XCTNSPredicateExpectation(predicate: empty, object: clear)], timeout: 3)
        XCTAssertEqual(result, .completed, "the search text was not cleared")
    }

    @MainActor
    func testKeypadTabSwitchesAfterDismissal() throws {
        let app = launch()
        try raiseKeyboard(app, typing: "Zzzzqx")
        expectShown(app.buttons["Open keypad"].firstMatch, "the empty state did not appear")
        tapEmptyArea(app)
        expectKeyboardGone(app, "a tap outside kept the keyboard")
        app.buttons["Keypad"].firstMatch.tap()
        expectShown(app.buttons["5"], "the keypad did not show after the keyboard left")
        XCTAssertTrue(app.buttons["Keypad"].firstMatch.isSelected)
    }

    @MainActor
    func testKeyboardStaysDownAfterReturningFromSettings() throws {
        let app = launch()
        try raiseKeyboard(app, typing: "Priya")
        app.buttons["Settings"].firstMatch.tap()
        let back = app.navigationBars.buttons.firstMatch
        XCTAssertTrue(back.waitForExistence(timeout: 10), "settings did not open")
        expectKeyboardGone(app, "the keyboard stayed up over settings")
        back.tap()
        expectShown(app.textFields[Self.placeholder], "the directory did not return")
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertFalse(app.keyboards.firstMatch.exists, "the keyboard came back after settings")
    }

    @MainActor
    func testOpeningAResultWithTheKeyboardUpShowsTheContact() throws {
        let app = launch()
        try raiseKeyboard(app, typing: "Priya")
        let row = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Priya Nair'"))
            .firstMatch
        expectShown(row, "the result did not appear")
        row.tap()
        XCTAssertTrue(
            app.buttons["Back to Directory"].waitForExistence(timeout: 10),
            "the contact detail did not open")
    }
}
