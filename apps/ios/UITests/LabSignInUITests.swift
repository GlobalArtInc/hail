import XCTest

final class LabSignInUITests: XCTestCase {
    private struct Lab {
        let url: String
        let user: String
        let password: String
    }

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
    func testSignInWithTheFormRegistersTheLabAccount() throws {
        guard let lab = Self.lab() else {
            throw XCTSkip("HAIL_LAB_URL, HAIL_LAB_USER and HAIL_LAB_PASSWORD are not set")
        }
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()

        let address = app.textFields["Server address or work e-mail"]
        XCTAssertTrue(address.waitForExistence(timeout: 30), "the address screen did not show")
        address.tap()
        address.typeText(lab.url)
        app.buttons["Continue"].tap()

        let password = app.secureTextFields.firstMatch
        XCTAssertTrue(password.waitForExistence(timeout: 60), "the password form did not show")
        let username = app.textFields.firstMatch
        username.tap()
        username.typeText(lab.user)
        password.tap()
        password.typeText(lab.password)
        app.buttons["Sign in"].tap()

        let registered = app.staticTexts["1 account registered"]
        let setupDone = app.buttons["Continue"]
        let deadline = Date.now.addingTimeInterval(120)
        while !registered.exists, Date.now < deadline {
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
}
