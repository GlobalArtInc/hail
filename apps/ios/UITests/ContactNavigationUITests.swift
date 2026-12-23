import XCTest

final class ContactNavigationUITests: XCTestCase {
    @MainActor
    private func openContact() -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = [
            "-HailBackend", "mock", "-HailMockScenario", "directory", "-HailMockTab", "directory",
            "-HailMockSearch", "Priya", "-HailMockOpenFirst", "1",
        ]
        app.launch()
        return app
    }

    @MainActor
    func testFavouriteSurvivesRelaunchAndCanBeRemoved() {
        continueAfterFailure = false
        let app = openContact()
        let back = app.buttons["Back to Directory"]
        XCTAssertTrue(back.waitForExistence(timeout: 30))
        let remove = app.buttons["Remove from favourites"].firstMatch
        if remove.exists { remove.tap() }
        app.buttons["Add to favourites"].firstMatch.tap()
        XCTAssertTrue(remove.waitForExistence(timeout: 5))
        app.terminate()
        app.launch()
        XCTAssertTrue(back.waitForExistence(timeout: 30))
        XCTAssertTrue(remove.exists)
        back.tap()
        app.buttons["Favourites"].firstMatch.tap()
        let call = app.buttons["Call Priya Nair"]
        XCTAssertTrue(call.waitForExistence(timeout: 5))
        app.buttons["favouriteContact"].firstMatch.tap()
        XCTAssertTrue(remove.waitForExistence(timeout: 5))
        remove.tap()
        app.buttons["Back to Favourites"].tap()
        expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: call)
        waitForExpectations(timeout: 5)
    }

    @MainActor
    func testEdgeSwipeLeavesTheContactDetail() {
        let app = openContact()
        let back = app.buttons["Back to Directory"]
        XCTAssertTrue(back.waitForExistence(timeout: 30), "the contact detail did not open")

        let edge = app.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0.5))
        let middle = app.coordinate(withNormalizedOffset: CGVector(dx: 0.8, dy: 0.5))
        edge.press(forDuration: 0.1, thenDragTo: middle)

        let gone = NSPredicate(format: "exists == false")
        expectation(for: gone, evaluatedWith: back)
        waitForExpectations(timeout: 10)
    }

    @MainActor
    func testBackButtonLeavesTheContactDetail() {
        let app = openContact()
        let back = app.buttons["Back to Directory"]
        XCTAssertTrue(back.waitForExistence(timeout: 30), "the contact detail did not open")
        back.tap()

        let gone = NSPredicate(format: "exists == false")
        expectation(for: gone, evaluatedWith: back)
        waitForExpectations(timeout: 10)
    }
}
