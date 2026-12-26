import XCTest

/// The Controls screen, used as a person would.
extension PlayTests {
  @MainActor private var haptics: XCUIElement { app.switches["Haptics"] }
  @MainActor private var size: XCUIElement { app.sliders["Size"] }
  @MainActor private func felt() -> [Int] { ["presses", "releases"].map(report) }

  @MainActor private func openControls() {
    app.buttons["Pause"].tap()
    app.buttons["Controls"].tap()
    XCTAssert(app.buttons["Done"].waitForExistence(timeout: 60))
  }

  /// The switch itself is at the end of its row. A tap on the words does nothing.
  @MainActor private func flipHaptics() {
    haptics.coordinate(withNormalizedOffset: CGVector(dx: 0.93, dy: 0.5)).tap()
  }

  @MainActor private func moveLeft() {
    let start = report("x")
    app.buttons["Left"].press(forDuration: 0.3)
    wait("the dot moves left") { self.report("x") < start }
  }

  @MainActor func testKeysUnderControlsLightAndTapButTheGameWaitsUntilDoneAndAfter() {
    open()
    waitUntilPlaying()
    moveLeft()
    let place = restingX()
    openControls()
    let before = felt()
    app.buttons["Right"].press(forDuration: 0.3)
    wait("it is felt") { self.felt() == before.map { $0 + 1 } }
    expectStandingStill()
    app.buttons["Play on"].tap()
    expectStandingStill()
    XCTAssert(app.buttons["Done"].exists)
    app.buttons["Done"].tap()
    XCTAssert(text("Paused").waitForExistence(timeout: 60))
    expectStandingStill()
    app.images["Game"].tap()
    waitUntilPlaying()
    XCTAssertEqual(report("x"), place, "nothing moved it, and nothing is still held")
  }

  @MainActor func testTheControlsButtonIsUnderThePausedWords() {
    open()
    waitUntilPlaying()
    app.buttons["Pause"].tap()
    let button = app.buttons["Controls"]
    XCTAssert(button.waitForExistence(timeout: 60))
    XCTAssertGreaterThanOrEqual(button.frame.minY, text("Paused").frame.maxY, "over none of the words")
    XCTAssertGreaterThanOrEqual(button.frame.height, 44)
  }

  @MainActor func testAtTheLargestTextControlsIsInTheGamesAreaAndOpens() {
    open("-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL")
    waitUntilPlaying()
    app.buttons["Pause"].tap()
    let button = app.buttons["Controls"]
    XCTAssert(button.waitForExistence(timeout: 60))
    let game = app.images["Game"].frame
    XCTAssert(game.insetBy(dx: -1, dy: -1).contains(button.frame), "\(button.frame) is not in \(game)")
    XCTAssertGreaterThanOrEqual(button.frame.minY, text("Paused").frame.maxY, "over none of the words")
    button.tap()
    XCTAssert(app.buttons["Done"].waitForExistence(timeout: 60))
    app.buttons["Done"].tap()
    app.images["Game"].tap()
    waitUntilPlaying()
  }

  @MainActor func testSizeAndHapticsChangeInTheMiddleOfAGame() {
    open()
    waitUntilPlaying()
    let approved = app.buttons["A"].frame.width
    moveLeft()
    XCTAssertEqual(felt(), [1, 1])
    let place = restingX()

    openControls()
    XCTAssertEqual(haptics.value as? String, "1")
    flipHaptics()
    XCTAssertEqual(haptics.value as? String, "0")
    size.adjust(toNormalizedSliderPosition: 0)
    wait("the keys follow") { self.app.buttons["A"].frame.width < approved - 1 }
    app.buttons["Done"].tap()
    app.images["Game"].tap()
    waitUntilPlaying()
    XCTAssertEqual(restingX(), place, "the same game, with nothing held")
    // The round key that paused was felt, before they were off.
    let quiet = felt()
    moveLeft()
    XCTAssertEqual(felt(), quiet, "nothing is felt")

    openControls()
    flipHaptics()
    wait("turning them on is felt") { self.report("presses") == quiet[0] + 1 }
    size.adjust(toNormalizedSliderPosition: 1)
    wait("the keys follow") { self.app.buttons["A"].frame.width > approved + 1 }
    app.buttons["Done"].tap()
    app.images["Game"].tap()
    waitUntilPlaying()
    let next = restingX(), before = felt()
    moveLeft()
    XCTAssertLessThan(restingX(), next)
    wait("and each key again") { self.felt() == before.map { $0 + 1 } }
  }

  @MainActor func testHapticsTurnedOffStayOffAfterARelaunch() {
    open()
    waitUntilPlaying()
    openControls()
    flipHaptics()
    app.buttons["Done"].tap()
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.terminate()
    app.launch()
    waitUntilPlaying()
    openControls()
    XCTAssertEqual(haptics.value as? String, "0")
  }

  @MainActor func testEachWayOfHoldingThePhoneKeepsTheSizeSetThere() {
    open()
    waitUntilPlaying()
    let a = app.buttons["A"], approved = a.frame.width
    openControls()
    size.adjust(toNormalizedSliderPosition: 0)
    wait("smaller upright") { a.frame.width < approved - 1 }
    let upright = a.frame.width
    XCUIDevice.shared.orientation = .landscapeLeft
    addTeardownBlock { @MainActor in XCUIDevice.shared.orientation = .portrait }
    let unit = min(app.frame.width, app.frame.height) / 393
    wait("sideways is as it was") { abs(a.frame.width - 65.3 * unit) < 0.5 }
    size.adjust(toNormalizedSliderPosition: 1)
    wait("larger sideways") { a.frame.width > 65.3 * unit + 1 }
    XCUIDevice.shared.orientation = .portrait
    wait("upright keeps its own") { abs(a.frame.width - upright) < 0.5 }
    app.buttons["Reset"].tap()
    wait("and back to the start") { abs(a.frame.width - approved) < 0.5 }
    XCUIDevice.shared.orientation = .landscapeLeft
    wait("sideways keeps its own") { a.frame.width > 65.3 * unit + 1 }
  }

  @MainActor func testAControllerWorksTheWholeScreen() {
    open("-pretend-controller")
    waitUntilPlaying()
    let start = report("x")
    app.buttons["Attach"].tap()
    wait("the keys make room") { !self.app.buttons["Right"].exists }
    let done = app.buttons["Done"]
    func press(_ button: String, until what: String, _ isSo: @escaping @MainActor () -> Bool) {
      app.buttons[button].tap()
      wait(what, isSo)
    }
    press("Tray", until: "it pauses") { self.text("Paused").exists }
    XCTAssertFalse(done.exists, "one press does one thing")
    press("Tray", until: "it opens") { done.exists }
    XCTAssertFalse(size.exists || app.sliders["Height"].exists)
    XCTAssert(haptics.isSelected)
    press("Push left", until: "off") { self.haptics.value as? String == "0" }
    press("Push up", until: "on Done") { done.isSelected && !self.haptics.isSelected }
    press("Push down", until: "back") { self.haptics.isSelected }
    // This controller's A is on the right.
    press("East", until: "on") { self.haptics.value as? String == "1" }
    press("South", until: "B goes back") { !done.exists }
    XCTAssert(text("Paused").exists)
    press("Tray", until: "it opens again") { done.exists }
    press("Push up", until: "on Done") { done.isSelected }
    press("East", until: "A on Done closes it") { !done.exists }
    expectStandingStill()
    XCTAssertEqual(report("x"), start)
    press("East", until: "A plays on") { !self.text("Paused").exists }
    waitUntilPlaying()
    XCTAssertEqual(report("x"), start, "nothing is still held")
  }

  @MainActor func testControlsIsStillOpenAfterLeavingAndComingBack() {
    open()
    waitUntilPlaying()
    openControls()
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.activate()
    XCTAssert(app.buttons["Done"].waitForExistence(timeout: 60))
    expectStandingStill()
  }
}
