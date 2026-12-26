import XCTest

/// What VoiceOver is given to say. The app writes each one down for these tests.
extension PlayTests {
  @MainActor private var spoken: [String] {
    let lines = try? String(contentsOf: folder.appending(path: "spoken"), encoding: .utf8)
    return (lines ?? "").split(separator: "\n").map(String.init)
  }

  @MainActor private func expect(_ words: [String], line: UInt = #line) {
    wait("it says \(words.last ?? "nothing")") { self.spoken.count >= words.count }
    XCTAssertEqual(spoken, words, line: line)
  }

  private var largest: [String] {
    ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
  }

  @MainActor private func openControlsBesideAController() {
    app.buttons["Attach"].tap()
    wait("the keys make room") { !self.app.buttons["Right"].exists }
    app.buttons["Tray"].tap()
    wait("it pauses") { self.text("Paused").exists }
    app.buttons["Tray"].tap()
    XCTAssert(app.buttons["Done"].waitForExistence(timeout: 60))
  }

  @MainActor func testPausesAndControllersAreSaidOnceEach() {
    open("-pretend-controller")
    waitUntilPlaying()
    app.buttons["Pause"].tap()
    var words = ["Paused."]
    expect(words)
    app.images["Game"].tap()
    waitUntilPlaying()
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.activate()
    waitUntilPlaying()
    XCTAssertEqual(spoken, words, "leaving and coming back")
    app.buttons["Attach"].tap()
    words.append("Controller connected.")
    expect(words)
    app.buttons["Detach"].tap()
    words.append("Paused. Your controller disconnected.")
    expect(words)
    app.images["Game"].tap()
    waitUntilPlaying()
    XCTAssertEqual(spoken, words)
  }

  @MainActor func testTheCartridgeComingOutIsSaidOnceWithHowToGoOn() throws {
    open()
    waitUntilPlaying()
    let slot = app.buttons["Cartridge"].coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
    slot.press(forDuration: 0.1, thenDragTo: slot.withOffset(CGVector(dx: 0, dy: -150)))
    XCTAssert(text("Press the cartridge in").waitForExistence(timeout: 60))
    expect(["Paused. Press the cartridge in."])
    app.buttons["Cartridge"].tap()
    XCTAssert(app.alerts.firstMatch.waitForExistence(timeout: 60))
    app.alerts.firstMatch.buttons["Keep playing"].tap()
    waitUntilPlaying()
    XCTAssertEqual(spoken, ["Paused. Press the cartridge in."])
  }

  @MainActor func testAMessageIsSaidOnceAndNotAgainInTheNextGame() throws {
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    try Data("not a save".utf8).write(to: folder.appending(path: "save"))
    open("-pretend-controller")
    XCTAssert(text("Your save was damaged").waitForExistence(timeout: 60))
    let words = ["Your save was damaged, so you may have lost some progress. The damaged file was kept."]
    expect(words)
    app.buttons["Start again"].tap()
    waitUntilPlaying()
    XCTAssert(text("Your save was damaged").exists)
    dismissTheMessage()
    XCTAssert(text("Your save was damaged").waitForNonExistence(timeout: 60))
    XCTAssertEqual(spoken, words)
  }

  /// That it ends after five seconds, and what is said then, is tested in the package.
  @MainActor func testTheWaitForAButtonIsSaidAndWhichOneItGot() {
    open("-pretend-controller")
    waitUntilPlaying()
    openControlsBesideAController()
    let before = ["Controller connected.", "Paused."]
    expect(before)
    let row = app.buttons["A"], old = row.value as? String
    row.tap()
    expect(before + ["Press a button for A."])
    app.buttons["West"].tap()
    wait("West is taken") { row.exists && row.value as? String != old }
    let taken = row.value as? String ?? ""
    wait("it says so") { self.spoken.count == before.count + 2 }
    XCTAssert(spoken.last?.hasPrefix("A is now on \(taken)") == true, spoken.last ?? "nothing")
  }

  @MainActor func testAControllerWithoutAButtonForAGetsOneAndSaysSo() throws {
    // Another controller of its kind had this button, and the pretend one lacks it.
    try leave(controls: #"{"controllers": {"Touch Controller": {"keys": {"a": "l3", "b": "south"}}}}"#)
    open("-pretend-controller")
    waitUntilPlaying()
    openControlsBesideAController()
    let news = "This controller has no button for A, so A is now on "
    XCTAssert(text(news).waitForExistence(timeout: 60))
    wait("it says so") { self.spoken.contains { $0.hasPrefix(news) } }
    XCTAssertNotEqual(app.buttons["A"].value as? String, "None")
    // On the switch for haptics, which it can work again.
    app.buttons["East"].tap()
    wait("its A presses") { self.app.switches["Haptics"].value as? String == "0" }
    app.buttons["Done"].tap()
    app.buttons["Controls"].tap()
    XCTAssert(app.buttons["Done"].waitForExistence(timeout: 60))
    XCTAssertFalse(text(news).exists)
    XCTAssertEqual(spoken.filter { $0.hasPrefix(news) }.count, 1)
    // The switch was saved, and with it the button chosen on the other controller.
    let place = folder.appending(path: "controls.json")
    let saved = try JSONSerialization.jsonObject(with: Data(contentsOf: place)) as? [String: Any]
    XCTAssertEqual(saved?["haptics"] as? Bool, false)
    let kind = (saved?["controllers"] as? [String: Any])?["Touch Controller"] as? [String: Any]
    XCTAssertEqual((kind?["keys"] as? [String: String])?["a"], "l3")
  }

  @MainActor func testAtTheLargestTextNewsComesIntoViewAndTheNextPushGoesBackToTheRow() {
    open(["-pretend-controller"] + largest)
    waitUntilPlaying()
    openControlsBesideAController()
    let (list, row, news) = (app.scrollViews.firstMatch, app.buttons["R"], text("was A. A is now on"))
    // The outline of the marked row sticks out a little.
    func isInView(_ thing: XCUIElement) -> Bool {
      thing.exists && list.frame.insetBy(dx: 0, dy: -3).contains(thing.frame)
    }
    wait("on R's row") {
      if !row.isSelected { self.app.buttons["Push down"].tap() }
      return row.isSelected
    }
    wait("East is taken") {
      // East is A, which chooses the row, and then the button for it.
      if !news.exists { self.app.buttons["East"].tap() }
      return news.exists
    }
    wait("the news is in view") { isInView(news) }
    app.buttons["Push left"].tap()
    wait("the row is back") { isInView(row) && !isInView(news) }
    XCTAssert(row.isSelected, "the push moved nothing else")
  }
}
