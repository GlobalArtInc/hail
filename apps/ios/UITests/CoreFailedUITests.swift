import XCTest

final class CoreFailedUITests: XCTestCase {
    @MainActor
    func testTheFailureScreenShowsTheCoreLogLinesAndOffersToShareThem() {
        let app = XCUIApplication()
        app.launchArguments = ["-HailBackend", "mock", "-HailMockScenario", "core-failed"]
        app.launch()

        let details = app.buttons["Details"]
        XCTAssertTrue(details.waitForExistence(timeout: 30), "the Details part did not show")
        XCTAssertTrue(app.buttons["Share details"].exists, "the share button did not show")
        let line = app.staticTexts.containing(
            NSPredicate(format: "label CONTAINS %@", "the core did not start")
        ).firstMatch
        XCTAssertFalse(line.exists, "the details must start collapsed")

        details.tap()
        XCTAssertTrue(line.waitForExistence(timeout: 5), "the core log lines did not show")
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.lifetime = .keepAlways
        shot.name = "expanded"
        add(shot)
    }
}
