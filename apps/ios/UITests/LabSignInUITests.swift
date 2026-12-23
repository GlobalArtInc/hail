import XCTest

final class LabSignInUITests: XCTestCase {
    private struct Lab {
        let url: String
        let user: String
        let password: String
    }

    private static let sheetService = "com.apple.SafariViewService"
    private static let addressField = "Server address or work e-mail"

    private static func lab() -> Lab? {
        let environment = ProcessInfo.processInfo.environment
        guard let url = environment["HAIL_LAB_URL"], !url.isEmpty,
            let user = environment["HAIL_LAB_USER"], !user.isEmpty,
            let password = environment["HAIL_LAB_PASSWORD"], !password.isEmpty
        else {
            return nil
        }
        return Lab(url: url, user: user, password: password)
    }

    @MainActor
    private func openTheSheet(for lab: Lab) -> (app: XCUIApplication, sheet: XCUIApplication) {
        let app = XCUIApplication()
        app.launch()

        let address = app.textFields[Self.addressField]
        XCTAssertTrue(address.waitForExistence(timeout: 30), "the address screen did not show")
        address.tap()
        address.typeText(lab.url)
        app.buttons["Continue"].tap()

        let sheet = XCUIApplication(bundleIdentifier: Self.sheetService)
        XCTAssertTrue(
            sheet.webViews.firstMatch.waitForExistence(timeout: 60),
            "the sign-in sheet did not show")
        return (app, sheet)
    }

    @MainActor
    func testSignInThroughTheSheetRegistersTheLabAccount() throws {
        guard let lab = Self.lab() else {
            throw XCTSkip("HAIL_LAB_URL, HAIL_LAB_USER and HAIL_LAB_PASSWORD are not set")
        }
        continueAfterFailure = false
        let (app, sheet) = openTheSheet(for: lab)

        let page = sheet.webViews.firstMatch
        let username = page.textFields.firstMatch
        XCTAssertTrue(username.waitForExistence(timeout: 60), "the sign-in page did not load")
        username.tap()
        username.typeText(lab.user)
        let password = page.secureTextFields.firstMatch
        password.tap()
        password.typeText(lab.password)
        page.buttons["Sign in"].tap()

        let registered = app.buttons["registeredLine"].firstMatch
        let setupDone = app.buttons["Continue"]
        let microphoneAlert = XCUIApplication(bundleIdentifier: "com.apple.springboard").alerts
            .buttons["Allow"].firstMatch
        let deadline = Date.now.addingTimeInterval(120)
        while !registered.exists, Date.now < deadline {
            if microphoneAlert.exists {
                microphoneAlert.tap()
            }
            if setupDone.exists, setupDone.isHittable {
                setupDone.tap()
            }
            _ = registered.waitForExistence(timeout: 2)
        }
        XCTAssertTrue(registered.exists, "the lab account did not register")
        XCTAssertTrue(
            app.staticTexts["Development server. Don't use it for real calls."].exists,
            "the development server banner is missing")
    }

    @MainActor
    func testCancelInTheSheetReturnsToTheAddress() throws {
        guard let lab = Self.lab() else {
            throw XCTSkip("HAIL_LAB_URL, HAIL_LAB_USER and HAIL_LAB_PASSWORD are not set")
        }
        continueAfterFailure = false
        let (app, sheet) = openTheSheet(for: lab)

        let cancel = sheet.buttons["Cancel"]
        XCTAssertTrue(cancel.waitForExistence(timeout: 30), "the sheet has no Cancel button")
        cancel.tap()

        XCTAssertTrue(
            app.textFields[Self.addressField].waitForExistence(timeout: 30),
            "the app did not return to the address screen")
        XCTAssertFalse(sheet.webViews.firstMatch.exists, "the sign-in sheet is still open")
    }
}
