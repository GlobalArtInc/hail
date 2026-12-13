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
