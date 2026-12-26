import XCTest

final class PlayTests: XCTestCase {
  @MainActor func testItOpensAndSaysThereAreNoGames() {
    let app = XCUIApplication()
    app.launch()
    XCTAssert(app.staticTexts["No games yet"].waitForExistence(timeout: 60))
  }
}
