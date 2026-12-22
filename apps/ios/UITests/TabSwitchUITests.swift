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
                app.staticTexts[title].waitForExistence(timeout: 1),
                "\(title) did not show at once")
            XCTAssertTrue(tab(title).isSelected, "\(title) is not the selected tab")
        }

        tab("Keypad").tap()
        XCTAssertTrue(tab("Keypad").isSelected, "Keypad is not the selected tab")
        XCTAssertFalse(app.staticTexts["Directory"].exists, "the directory stayed visible")
    }
}
