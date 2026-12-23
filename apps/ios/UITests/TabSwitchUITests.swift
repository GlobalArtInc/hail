import XCTest

final class TabSwitchUITests: XCTestCase {
    @MainActor
    func testTappingATabShowsItsScreenAtOnce() {
        let app = XCUIApplication()
        app.launchArguments = [
            "-HailBackend", "mock", "-HailMockScenario", "main", "-HailMockTab", "keypad",
        ]
        app.launch()

        let tab = { (title: String) in app.buttons[title].firstMatch }
        XCTAssertTrue(tab("Keypad").waitForExistence(timeout: 30), "the tab bar did not appear")

        for title in ["Favourites", "Recents", "Directory"] {
            tab(title).tap()
            XCTAssertTrue(
                Self.waitUntilShown(app.staticTexts[title], timeout: 1),
                "\(title) did not show at once")
            XCTAssertTrue(tab(title).isSelected, "\(title) is not the selected tab")
        }

        tab("Keypad").tap()
        XCTAssertTrue(tab("Keypad").isSelected, "Keypad is not the selected tab")
        XCTAssertFalse(
            Self.isShown(app.staticTexts["Directory"]), "the directory stayed visible")
    }

    private static let titles = ["Keypad", "Favourites", "Recents", "Directory"]
    private static let searchPlaceholder = "Search people and numbers"

    @MainActor
    private static func isShown(_ element: XCUIElement) -> Bool {
        element.exists && element.isHittable
    }

    @MainActor
    private static func waitUntilShown(_ element: XCUIElement, timeout: TimeInterval) -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if isShown(element) {
                return true
            }
            usleep(50_000)
        }
        return isShown(element)
    }

    @MainActor
    private static func visible(_ query: XCUIElementQuery) -> XCUIElement {
        query.allElementsBoundByIndex.first(where: { $0.isHittable }) ?? query.firstMatch
    }

    @MainActor
    private func launch() -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = [
            "-HailBackend", "mock", "-HailMockScenario", "main", "-HailMockTab", "keypad",
        ]
        app.launch()
        XCTAssertTrue(
            app.buttons["Keypad"].firstMatch.waitForExistence(timeout: 30),
            "the tab bar did not appear")
        return app
    }

    @MainActor
    private func anchor(_ title: String, in app: XCUIApplication) -> XCUIElement {
        title == "Keypad" ? app.buttons["5"] : app.staticTexts[title]
    }

    @MainActor
    private func open(_ title: String, in app: XCUIApplication) {
        app.buttons[title].firstMatch.tap()
        XCTAssertTrue(
            Self.waitUntilShown(anchor(title, in: app), timeout: 2), "\(title) did not show")
    }

    @MainActor
    func testTabsKeepTheirStateAcrossSwitches() {
        let app = launch()
        for digit in ["1", "2", "3"] {
            app.buttons[digit].tap()
        }

        open("Recents", in: app)
        app.buttons["Missed"].tap()
        XCTAssertTrue(app.buttons["Missed"].isSelected)

        open("Directory", in: app)
        let search = app.textFields[Self.searchPlaceholder]
        search.tap()
        search.typeText("abc")
        app.keyboards.buttons.matching(NSPredicate(format: "label ==[c] 'search'")).firstMatch.tap()

        for title in Self.titles {
            open(title, in: app)
        }

        open("Keypad", in: app)
        XCTAssertEqual(app.staticTexts["Number or name"].firstMatch.value as? String, "123")
        open("Recents", in: app)
        XCTAssertTrue(app.buttons["Missed"].isSelected, "the filter was reset")
        open("Directory", in: app)
        XCTAssertEqual(search.value as? String, "abc")
    }

    @MainActor
    func testHiddenTabsAreOutOfReach() {
        let app = launch()
        for title in Self.titles {
            open(title, in: app)
            for other in Self.titles where other != title && other != "Keypad" {
                XCTAssertFalse(
                    Self.isShown(app.staticTexts[other]), "\(other) is reachable on \(title)")
            }
            let hittable = app.buttons.matching(identifier: "Settings")
                .allElementsBoundByIndex.filter(\.isHittable)
            XCTAssertEqual(hittable.count, 1, "the header is duplicated on \(title)")
        }
    }

    @MainActor
    func testLayoutIsStableAcrossSwitches() {
        let app = launch()
        let bar = app.otherElements["Sections"]
        var baseline: [String: [CGRect]] = [:]
        for title in Self.titles {
            open(title, in: app)
            baseline[title] = [
                bar.frame, Self.visible(app.buttons.matching(identifier: "Settings")).frame,
                anchor(title, in: app).frame,
            ]
        }

        for _ in 0..<2 {
            for from in Self.titles {
                for to in Self.titles where to != from {
                    open(from, in: app)
                    open(to, in: app)
                    guard let expected = baseline[to] else {
                        return XCTFail("no baseline for \(to)")
                    }
                    let actual = [
                        bar.frame, Self.visible(app.buttons.matching(identifier: "Settings")).frame,
                        anchor(to, in: app).frame,
                    ]
                    for (index, name) in ["tab bar", "settings", "anchor"].enumerated() {
                        XCTAssertTrue(
                            Self.same(actual[index], expected[index]),
                            "\(name) moved on \(from) to \(to): \(actual[index]) vs \(expected[index])"
                        )
                    }
                }
            }
        }
    }

    @MainActor
    func testKeyboardDoesNotMoveTheLayout() throws {
        let app = XCUIApplication()
        app.launchArguments = [
            "-HailBackend", "mock", "-HailMockScenario", "directory", "-HailMockTab", "keypad",
        ]
        app.launch()
        let bar = app.otherElements["Sections"]
        let key = app.buttons["5"]
        XCTAssertTrue(key.waitForExistence(timeout: 30), "the keypad did not appear")
        let keyFrame = key.frame
        let barFrame = bar.frame

        open("Directory", in: app)
        let search = app.textFields[Self.searchPlaceholder]
        search.tap()
        guard app.keyboards.firstMatch.waitForExistence(timeout: 3) else {
            throw XCTSkip("hardware keyboard")
        }
        search.typeText("Zzzzqx")
        let actions = app.buttons.matching(identifier: "Open keypad")
        let deadline = Date().addingTimeInterval(10)
        while !Self.visible(actions).isHittable && Date() < deadline {
            usleep(100_000)
        }
        let action = Self.visible(actions)
        XCTAssertTrue(action.isHittable, "the empty state is missing or under the keyboard")
        XCTAssertTrue(
            Self.sameOrigin(bar.frame, barFrame),
            "the tab bar moved with the keyboard: \(bar.frame) vs \(barFrame)")

        action.tap()
        XCTAssertTrue(Self.waitUntilShown(key, timeout: 2), "the keypad is covered")
        XCTAssertTrue(
            Self.same(key.frame, keyFrame), "the keypad moved: \(key.frame) vs \(keyFrame)")
        XCTAssertTrue(
            Self.sameOrigin(bar.frame, barFrame),
            "the tab bar moved: \(bar.frame) vs \(barFrame)")
        let gone = NSPredicate(format: "exists == false")
        expectation(for: gone, evaluatedWith: app.keyboards.firstMatch)
        waitForExpectations(timeout: 2)

        open("Directory", in: app)
        XCTAssertFalse(
            app.keyboards.firstMatch.exists, "the keyboard came back with the Directory tab")
    }

    private static func sameOrigin(_ a: CGRect, _ b: CGRect) -> Bool {
        abs(a.minX - b.minX) <= 0.5 && abs(a.minY - b.minY) <= 0.5 && abs(a.width - b.width) <= 0.5
    }

    private static func same(_ a: CGRect, _ b: CGRect) -> Bool {
        abs(a.minX - b.minX) <= 0.5 && abs(a.minY - b.minY) <= 0.5
            && abs(a.width - b.width) <= 0.5 && abs(a.height - b.height) <= 0.5
    }
}

final class SettingsNavigationUITests: XCTestCase {
    @MainActor
    func testSectionsOpenOnFirstTapAndBackReturnsOneLevel() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = [
            "-HailBackend", "mock", "-HailMockScenario", "main", "-HailMockTab", "keypad",
        ]
        app.launch()
        let settings = app.buttons["Settings"].firstMatch
        XCTAssertTrue(settings.waitForExistence(timeout: 30))
        try XCTUnwrap(
            app.buttons.matching(identifier: "Settings").allElementsBoundByIndex.first(
                where: \.isHittable)
        ).tap()
        let title = app.staticTexts["Settings"].firstMatch
        XCTAssertTrue(title.waitForExistence(timeout: 5))
        for (section, content) in [
            ("Accounts", "Call from"), ("Device and network", "This iPhone"),
            ("Privacy", "Call history"), ("About", "Updates come from the App Store."),
        ] {
            let row = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", section))
                .firstMatch
            XCTAssertTrue(row.waitForExistence(timeout: 3), section)
            row.tap()
            XCTAssertTrue(app.staticTexts[content].firstMatch.waitForExistence(timeout: 3), section)
            XCTAssertFalse(title.exists && title.isHittable, section)
            if section == "About" {
                app.buttons["Open-source licences"].tap()
                XCTAssertTrue(
                    app.navigationBars["Open-source licences"].waitForExistence(timeout: 3))
                app.navigationBars.buttons.firstMatch.tap()
                XCTAssertTrue(app.staticTexts[content].waitForExistence(timeout: 3))
            }
            app.navigationBars.buttons.firstMatch.tap()
            XCTAssertTrue(title.waitForExistence(timeout: 3))
            XCTAssertTrue(row.isHittable)
        }
        app.navigationBars.buttons.firstMatch.tap()
        XCTAssertTrue(app.buttons["5"].waitForExistence(timeout: 3))
    }
}

final class KeypadEditingUITests: XCTestCase {
    @MainActor
    func testHistoryMatchShowsNumberInsteadOfSIPAddress() {
        let app = XCUIApplication()
        app.launchArguments = [
            "-HailBackend", "mock", "-HailMockScenario", "keypad", "-HailMockTab", "keypad",
            "-HailMockDigits", "+12025550142",
        ]
        app.launch()
        let suggestion = app.buttons["keypadSuggestion"].firstMatch
        XCTAssertTrue(suggestion.waitForExistence(timeout: 15))
        XCTAssertEqual(suggestion.label, "Call +12025550142")
        XCTAssertTrue(suggestion.isHittable)
    }

    @MainActor
    func testInternationalPrefixAndDeleteWhileConnecting() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = [
            "-HailBackend", "mock", "-HailMockScenario", "main-connecting", "-HailMockTab",
            "keypad",
            "-HailMockDigits", "15550142",
        ]
        app.launch()
        let plus = app.buttons["+"].firstMatch
        XCTAssertTrue(plus.waitForExistence(timeout: 30))
        XCTAssertTrue(app.buttons["pendingLine"].firstMatch.isHittable)
        plus.tap()
        let number = app.staticTexts["Number or name"].firstMatch
        XCTAssertEqual(number.value as? String, "+15550142")
        XCTAssertFalse(plus.isEnabled)
        let delete = app.buttons["Delete last digit"]
        delete.tap()
        XCTAssertEqual(number.value as? String, "+1555014")
        delete.press(forDuration: 0.8)
        XCTAssertFalse(delete.isEnabled)
        XCTAssertTrue(plus.isEnabled)
    }
}
