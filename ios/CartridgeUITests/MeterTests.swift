import XCTest

extension PlayTests {
  /// The sums are tested in the package. This looks whether the app hands it all it should.
  @MainActor func testTheMeterCountsWhatIsPlayedAndNotThePause() throws {
    func line() throws -> String { try String(contentsOf: folder.appending(path: "how-playing-feels.txt"), encoding: .utf8) }
    func pause() {
      app.buttons["Pause"].tap()
      XCTAssert(app.buttons["Start measuring"].waitForExistence(timeout: 60))
    }
    open("-measure")
    waitUntilPlaying()
    app.buttons["A"].press(forDuration: 0.3)
    wait("the speaker is given sound") { self.report("helpings") > 10 }
    pause()
    let played = try line()
    print(played)
    XCTAssert(played.contains("Shaders: game ") && played.contains("controller "), "the launch")
    XCTAssert(played.contains(", of 1; pictures "), "one press reached the screen")
    for nothing in ["pictures 0,", "gap 0.0 ms", "controller 0.0 ", "waiting 0 to 0 ms", "game none", "controller none", "rest none"] {
      XCTAssertFalse(played.contains(nothing), nothing)
    }
    XCTAssert(played.contains("SIDEWAYS not played") && played.contains("0 s: heat "))
    XCTAssertFalse(app.buttons["Copy 0 s"].exists)

    app.buttons["Start measuring"].tap()
    XCTAssert(app.buttons["Copy 0 s"].waitForExistence(timeout: 60))
    app.buttons["Play on"].tap()
    waitUntilPlaying()
    XCUIDevice.shared.orientation = .landscapeLeft
    addTeardownBlock { @MainActor in XCUIDevice.shared.orientation = .portrait }
    wait("the picture is beside the keys") { self.app.images["Game"].frame.minX > self.app.buttons["Right"].frame.maxX }
    waitUntilPlaying()
    pause()
    XCTAssertFalse(try line().contains("not played"), "both ways of holding it")
    XCTAssert(try line().contains(", of 0; pictures "), "the first press is forgotten")
  }
}
