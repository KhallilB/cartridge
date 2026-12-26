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

  // MARK: A controller's buttons

  /// Attached, paused and on the Controls screen, by the controller alone.
  @MainActor private func openControlsByController() {
    app.buttons["Attach"].tap()
    wait("the keys make room") { !self.app.buttons["Right"].exists }
    app.buttons["Tray"].tap()
    wait("it pauses") { self.text("Paused").exists }
    app.buttons["Tray"].tap()
    XCTAssert(app.buttons["Done"].waitForExistence(timeout: 60))
  }

  @MainActor private func playOnByController(pressing button: String) {
    app.buttons["Done"].tap()
    wait("it plays on") {
      if self.text("Paused").exists { self.app.buttons[button].tap() }
      return !self.text("Paused").exists
    }
    waitUntilPlaying()
  }

  /// Chooses again if the wait ran out before the press got there.
  @MainActor private func give(_ button: String, to row: XCUIElement, choosing choose: String? = nil) {
    let before = row.value as? String
    wait("\(button) is taken") {
      if self.text("Press a button for").exists {
        self.app.buttons[button].tap()
      } else if row.exists {
        if row.value as? String != before { return true }
        if let choose { self.app.buttons[choose].tap() } else { row.tap() }
      }
      return false
    }
  }

  @MainActor private func expectTheGamesA(on button: String) {
    let seen = report("a")
    wait("\(button) is the game's A") {
      self.app.buttons[button].tap()
      return self.report("a") > seen
    }
  }

  @MainActor func testAChangedToTheLeftButtonStaysAndMovesTheGamesA() {
    open("-pretend-controller")
    waitUntilPlaying()
    openControlsByController()
    let row = app.buttons["A"]
    let before = row.value as? String
    app.buttons["Push down"].tap()
    app.buttons["Push down"].tap()
    wait("on A's row") { row.isSelected }
    give("West", to: row, choosing: "East")
    XCTAssertNotEqual(row.value as? String, before)
    let after = row.value as? String
    playOnByController(pressing: "West")
    expectTheGamesA(on: "West")

    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.terminate()
    app.launch()
    waitUntilPlaying()
    openControlsByController()
    XCTAssertEqual(row.value as? String, after)
    playOnByController(pressing: "West")
    let seen = report("a")
    app.buttons["East"].tap()
    waitUntilPlaying()
    XCTAssertEqual(report("a"), seen, "the old button is A no longer")
    expectTheGamesA(on: "West")
  }

  @MainActor func testAButtonInUseSwapsAndSaysSo() {
    open("-pretend-controller")
    waitUntilPlaying()
    openControlsByController()
    let (a, r) = (app.buttons["A"], app.buttons["R"])
    let (first, second) = (a.value as? String, r.value as? String)
    give("R1", to: a)
    XCTAssert(text("was R. R is now on").waitForExistence(timeout: 60))
    XCTAssertEqual(a.value as? String, second)
    XCTAssertEqual(r.value as? String, first)
    app.buttons["Reset"].tap()
    wait("back as it came") { a.value as? String == first && r.value as? String == second }
  }

  @MainActor func testXboxOrderChangesWhichButtonPressesAndWhichGoesBack() {
    open("-pretend-controller")
    waitUntilPlaying()
    openControlsByController()
    let order = app.switches["Xbox order"]
    app.buttons["Push down"].tap()
    wait("on the switch") { order.isSelected }
    app.buttons["East"].tap()
    wait("on") { order.value as? String == "1" }
    // A is at the bottom now.
    app.buttons["South"].tap()
    wait("off") { order.value as? String == "0" }
    app.buttons["South"].tap()
    wait("South is B again") { !self.app.buttons["Done"].exists }
  }

  @MainActor func testAControllerThatLeavesTakesItsRowsAndTheWait() {
    open("-pretend-controller")
    waitUntilPlaying()
    openControlsByController()
    app.buttons["A"].tap()
    XCTAssert(text("Press a button for A").waitForExistence(timeout: 60))
    app.buttons["Detach"].tap()
    XCTAssert(text("Connect a controller to change its buttons.").waitForExistence(timeout: 60))
    app.buttons["Attach"].tap()
    XCTAssert(app.switches["Xbox order"].waitForExistence(timeout: 60))
    XCTAssertFalse(text("Press a button for A").exists, "nothing waits any more")
    app.buttons["Done"].tap()
    expectStandingStill()
  }

  @MainActor func testBesideAControllerControlsFillsTheScreen() {
    open("-pretend-controller")
    waitUntilPlaying()
    openControls()
    let done = app.buttons["Done"]
    XCTAssert(app.images["Game"].frame.contains(done.frame), "keys to keep in view")
    XCTAssert(app.buttons["Play on"].exists)
    app.buttons["Attach"].tap()
    wait("it takes the screen") { done.frame.maxY < self.app.images["Game"].frame.minY }
    XCTAssertFalse(app.buttons["Play on"].exists || app.buttons["Cartridge"].exists, "nothing behind it is reached")
  }

  @MainActor func testATappedRowIsTheMarkedOneAndTakesAFullTouch() {
    open("-pretend-controller")
    waitUntilPlaying()
    openControlsByController()
    let order = app.switches["Xbox order"]
    order.coordinate(withNormalizedOffset: CGVector(dx: 0.93, dy: 0.5)).tap()
    wait("the switch is marked") { order.isSelected }
    let row = app.buttons["B"]
    XCTAssertGreaterThanOrEqual(row.frame.height, 44)
    give("West", to: row)
    XCTAssert(row.isSelected)
    app.buttons["Reset"].tap()
    wait("Reset is marked") { self.app.buttons["Reset"].isSelected }
  }

  @MainActor func testAButtonHeldOnDoneNeverPlaysOn() {
    open("-pretend-controller")
    waitUntilPlaying()
    openControlsByController()
    let done = app.buttons["Done"]
    app.buttons["Push up"].tap()
    wait("on Done") { done.isSelected }
    app.buttons["Hold East"].tap()
    wait("it closes") { !done.exists }
    app.buttons["Push up"].tap()
    XCTAssert(text("Paused").exists)
    expectStandingStill()
    app.buttons["East"].tap()
    app.buttons["East"].tap()
    waitUntilPlaying()
  }

  @MainActor func testLeavingDuringAWaitEndsIt() {
    open("-pretend-controller")
    waitUntilPlaying()
    openControlsByController()
    app.buttons["A"].tap()
    XCTAssert(text("Press a button for A").waitForExistence(timeout: 60))
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.activate()
    XCTAssert(app.buttons["Done"].waitForExistence(timeout: 60))
    XCTAssertFalse(text("Press a button for A").exists)
  }

  @MainActor func testControlsSaysWhenThereIsMoreBelow() {
    open("-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL")
    waitUntilPlaying()
    XCUIDevice.shared.orientation = .landscapeLeft
    addTeardownBlock { @MainActor in XCUIDevice.shared.orientation = .portrait }
    openControls()
    let more = app.images["More below"]
    XCTAssert(more.waitForExistence(timeout: 60))
    wait("it goes at the end") {
      self.app.scrollViews.firstMatch.swipeUp()
      return !more.exists
    }
  }

  @MainActor func testWithoutAControllerTurningThePhoneDoesNotScrollControls() {
    // Controls fills the screen at this size, so turning the phone leaves it far less height.
    open("-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL")
    waitUntilPlaying()
    openControls()
    let done = app.buttons["Done"]
    app.buttons["Reset"].tap()
    for _ in 0..<4 { app.scrollViews.firstMatch.swipeDown() }
    Thread.sleep(forTimeInterval: 1)
    XCTAssertGreaterThanOrEqual(size.frame.minY, done.frame.maxY - 1, "at the top before it turns")
    let upright = done.frame
    XCUIDevice.shared.orientation = .landscapeLeft
    addTeardownBlock { @MainActor in XCUIDevice.shared.orientation = .portrait }
    wait("it turns") { done.frame != upright }
    Thread.sleep(forTimeInterval: 2)
    XCTAssertGreaterThanOrEqual(size.frame.minY, done.frame.maxY - 1, "it scrolled by itself")
  }

  @MainActor func testAtTheLargestTextTheMessagesScrollWithTheRows() {
    open("-pretend-controller", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL")
    waitUntilPlaying()
    openControlsByController()
    // By controller, as a row this large can be out of a finger's reach.
    app.buttons["Push down"].tap()
    app.buttons["Push down"].tap()
    app.buttons["East"].tap()
    XCTAssert(text("Press a button for A").waitForExistence(timeout: 60))
    app.buttons["R1"].tap()
    let news = NSPredicate(format: "label CONTAINS %@", "was R")
    XCTAssert(text("was R").waitForExistence(timeout: 60))
    XCTAssert(app.scrollViews.firstMatch.staticTexts.containing(news).firstMatch.exists)
  }

  @MainActor func testAFingerStillDownAsControlsClosesNeverPlaysOn() {
    open("-close-on-a-key")
    waitUntilPlaying()
    app.buttons["Pause"].tap()
    app.buttons["Controls"].tap()
    let done = app.buttons["Done"]
    XCTAssert(done.waitForExistence(timeout: 60))
    app.buttons["Right"].press(forDuration: 2)
    XCTAssertFalse(done.exists, "it closed under the finger")
    XCTAssert(text("Paused").exists)
    expectStandingStill()
  }
}
