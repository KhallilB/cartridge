import XCTest

extension PlayTests {
  /// The sums are tested in the package. This looks whether the app hands it all it should.
  @MainActor func testTheMeterCountsWhatIsPlayed() throws {
    open("-measure")
    waitUntilPlaying()
    app.buttons["A"].press(forDuration: 0.3)
    wait("the speaker is given sound") { self.report("helpings") > 10 }
    app.buttons["Pause"].tap()
    XCTAssert(text("Paused").waitForExistence(timeout: 60))
    let line = try String(contentsOf: folder.appending(path: "how-playing-feels.txt"), encoding: .utf8)
    XCTAssert(line.contains(", of 1; pictures "), "one press reached the screen")
    for nothing in ["pictures 0,", "draw 0 times", "gap 0.0 ms", "waiting 0 to 0 ms"] { XCTAssertFalse(line.contains(nothing), nothing) }
  }
}
