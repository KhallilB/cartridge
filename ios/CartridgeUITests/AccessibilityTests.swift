import XCTest

/// Played without seeing it, with large text, more contrast or less motion.
extension PlayTests {
  private static let largest = ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
  private static let keys = ["A", "B", "Select", "Start", "Right", "Left", "Up", "Down", "R", "L"]

  // MARK: Keys through VoiceOver

  /// Does what VoiceOver would with the element of this name: its double tap, or one of its actions.
  @MainActor private func voice(_ name: String, _ action: String = "") throws {
    let place = folder.appending(path: "voice")
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    try Data("\(name):\(action)".utf8).write(to: place, options: .atomic)
    wait("\(name) \(action) is done") { !FileManager.default.fileExists(atPath: place.path) }
  }

  @MainActor private func isHeld(_ key: String) -> Bool { app.buttons[key].value as? String == "Held" }

  @MainActor private func holdRight() throws {
    try voice("Right", "Hold")
    wait("Right says it is held") { self.isHeld("Right") }
  }

  @MainActor func testEveryKeyCanBeHeldAndLetGoWithoutAFinger() throws {
    open("-pretend-voiceover")
    waitUntilPlaying()
    for key in Self.keys {
      XCTAssertFalse(isHeld(key), key)
      try voice(key, "Hold")
      wait("\(key) says it is held") { self.isHeld(key) }
      try voice(key, "Let go")
      wait("\(key) no longer does") { !self.isHeld(key) }
    }
    let start = report("x")
    try holdRight()
    wait("the dot moves") { self.report("x") > start }
    try voice("Left", "Hold")
    wait("only one way is held") { self.isHeld("Left") && !self.isHeld("Right") }
    waitUntilPlaying()
  }

  @MainActor func testADoubleTapReachesTheGameOnce() throws {
    open("-pretend-voiceover")
    waitUntilPlaying()
    let seen = report("a")
    try voice("A")
    wait("the game sees A") { self.report("a") > seen }
    XCTAssertFalse(isHeld("A"))
  }

  @MainActor func testPausingLetsGoOfAHeldKey() throws {
    open("-pretend-voiceover")
    waitUntilPlaying()
    try holdRight()
    try voice("Pause")
    XCTAssert(text("Paused").waitForExistence(timeout: 60))
    XCTAssertFalse(isHeld("Right"))
    try voice("Play on")
    waitUntilPlaying()
    XCTAssertFalse(isHeld("Right"))
  }

  @MainActor func testAKeyHeldWhilePausedOnlyPlaysOn() throws {
    open("-pretend-voiceover")
    waitUntilPlaying()
    try voice("Pause")
    XCTAssert(text("Paused").waitForExistence(timeout: 60))
    try voice("Right", "Hold")
    waitUntilPlaying()
    XCTAssertFalse(isHeld("Right"))
  }

  @MainActor func testLeavingTheAppLetsGoOfAHeldKey() throws {
    open("-pretend-voiceover")
    waitUntilPlaying()
    try holdRight()
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.activate()
    waitUntilPlaying()
    XCTAssertFalse(isHeld("Right"))
  }

  @MainActor func testNoKeyIsHeldUnderOrAfterControls() throws {
    open("-pretend-voiceover")
    waitUntilPlaying()
    try holdRight()
    try voice("Pause")
    app.buttons["Controls"].tap()
    XCTAssert(app.buttons["Done"].waitForExistence(timeout: 60))
    XCTAssertFalse(isHeld("Right"))
    try voice("Right", "Hold")
    XCTAssertFalse(isHeld("Right"), "nor while it is open")
    app.buttons["Done"].tap()
    expectStandingStill()
    try voice("Play on")
    waitUntilPlaying()
    XCTAssertFalse(isHeld("Right"))
  }

  @MainActor func testAControllerArrivingLetsGoOfAHeldKey() throws {
    open("-pretend-voiceover", "-pretend-controller")
    waitUntilPlaying()
    try holdRight()
    app.buttons["Attach"].tap()
    wait("the keys make room") { !self.app.buttons["Right"].exists }
    let place = restingX()
    app.buttons["Detach"].tap()
    XCTAssert(text("Your controller disconnected").waitForExistence(timeout: 60))
    try voice("Play on")
    waitUntilPlaying()
    XCTAssertFalse(isHeld("Right"))
    XCTAssertEqual(restingX(), place)
  }

  @MainActor func testStartingAgainLetsGoOfAHeldKey() throws {
    open("-pretend-voiceover", "-pretend-controller")
    waitUntilPlaying()
    let middle = report("x")
    try holdRight()
    wait("the dot moves") { self.report("x") > middle }
    app.buttons["Start again"].tap()
    wait("the game starts from its beginning") { self.report("x") == middle }
    waitUntilPlaying()
    XCTAssertFalse(isHeld("Right"))
    XCTAssertEqual(restingX(), middle)
  }

  @MainActor func testTheCartridgeComesOutAndGoesInWithoutADrag() throws {
    open("-pretend-voiceover")
    waitUntilPlaying()
    try holdRight()
    try voice("Cartridge", "Pull out")
    XCTAssert(text("Press the cartridge in").waitForExistence(timeout: 60))
    XCTAssertEqual(app.buttons["Cartridge"].value as? String, "Out")
    XCTAssertFalse(isHeld("Right"))
    try voice("Cartridge", "Press in")
    XCTAssert(app.alerts.firstMatch.waitForExistence(timeout: 60))
  }

  @MainActor func testAThumbCanSlideOnTheWholeDPad() {
    open()
    waitUntilPlaying()
    let pad = app.descendants(matching: .any)["D-pad"].firstMatch
    XCTAssert(pad.waitForExistence(timeout: 60))
    for way in ["Right", "Left", "Up", "Down"] {
      XCTAssert(pad.frame.insetBy(dx: -1, dy: -1).contains(app.buttons[way].frame), way)
    }
  }

  @MainActor func testEscapeAndTabLeaveTheGameAlone() {
    open()
    waitUntilPlaying()
    let place = restingX()
    app.typeKey(.escape, modifierFlags: [])
    app.typeKey(.tab, modifierFlags: [])
    waitUntilPlaying()
    XCTAssertEqual(restingX(), place)
    XCTAssertFalse(text("Paused").exists || app.alerts.firstMatch.exists)
    app.buttons["Pause"].tap()
    app.buttons["Controls"].tap()
    XCTAssert(app.buttons["Done"].waitForExistence(timeout: 60))
    app.typeKey(.tab, modifierFlags: [])
    app.typeKey(.escape, modifierFlags: [])
    expectStandingStill()
    if app.buttons["Done"].exists { app.buttons["Done"].tap() }
    app.images["Game"].tap()
    waitUntilPlaying()
  }

  // MARK: Apple's audit

  /// The screens a player meets, each with how to get there. The wait for a button is short, so each look has its own.
  @MainActor private func eachScreen(
    _ settings: [String] = [], isSideways: Bool = false, _ looks: (@MainActor (String) throws -> Void)...
  ) throws {
    func look(_ screen: String) throws { for look in looks { try look(screen) } }
    func start(_ arguments: String...) {
      XCUIDevice.shared.orientation = .portrait
      app.launchArguments = arguments + settings
      app.launchEnvironment["CARTRIDGE_SAVES"] = folder.path
      app.launch()
      waitUntilPlaying()
      if isSideways { XCUIDevice.shared.orientation = .landscapeLeft }
      let game = app.images["Game"]
      wait("the phone has turned") { (self.app.frame.width > self.app.frame.height) == isSideways && game.exists }
    }
    addTeardownBlock { @MainActor in XCUIDevice.shared.orientation = .portrait }
    start("-pretend-voiceover")
    try look("playing")
    try voice("Pause")
    XCTAssert(app.buttons["Controls"].waitForExistence(timeout: 60))
    try look("paused")
    app.buttons["Controls"].tap()
    XCTAssert(app.buttons["Done"].waitForExistence(timeout: 60))
    goToTheEnd(text("Connect a controller to change its buttons."))
    try look("controls")
    app.buttons["Done"].tap()
    try voice("Cartridge")
    XCTAssert(app.alerts.firstMatch.waitForExistence(timeout: 60))
    try look("question")

    start("-pretend-voiceover", "-attached")
    wait("the keys make room") { !self.app.buttons["Right"].exists }
    try look("playing beside a controller")
    try voice("Pause")
    XCTAssert(app.buttons["Controls"].waitForExistence(timeout: 60))
    try look("paused beside a controller")
    app.buttons["Controls"].tap()
    XCTAssert(app.buttons["Done"].waitForExistence(timeout: 60))
    goToTheEnd(app.buttons["Reset"])
    try look("controls beside a controller")
    for look in looks { try lookAtTheWait(look) }

    app.terminate()
    try? FileManager.default.removeItem(at: folder)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    try Data("not a save".utf8).write(to: folder.appending(path: "save"))
    start()
    XCTAssert(text("Your save was damaged").waitForExistence(timeout: 60))
    try look("message")
    app.terminate()
    try FileManager.default.removeItem(at: folder)
  }

  /// Where the rows below the first screenful are seen whole.
  @MainActor private func goToTheEnd(_ last: XCUIElement) {
    let list = app.scrollViews.firstMatch
    wait("the end of the list") {
      list.swipeUp()
      return last.frame.maxY <= list.frame.maxY
    }
  }

  /// It ends by itself after five seconds. On a slow Mac it is started and looked at again.
  @MainActor private func lookAtTheWait(_ look: @MainActor (String) throws -> Void) throws {
    let row = app.buttons["A"], waiting = text("Press a button for A")
    for _ in 0..<10 where !row.isHittable { app.scrollViews.firstMatch.swipeDown(velocity: .slow) }
    for _ in 0..<5 {
      row.tap()
      XCTAssert(waiting.waitForExistence(timeout: 60))
      try look("waiting for a button")
      if waiting.exists { return }
      XCTAssert(row.waitForExistence(timeout: 60))
    }
    XCTFail("it always ended before it was looked at")
  }

  /// Words and buttons lie side by side or one in another, and none leaves its place.
  /// What a list holds may leave it at the top and bottom, and is looked at apart from what is around it.
  @MainActor private func expectApart(_ screen: String) throws {
    var parts: [(room: CGRect, items: [(name: String, frame: CGRect)])] = []
    let isAsking = app.alerts.firstMatch.exists
    let drawn = Self.keys + ["Pause", "Play on", "Cartridge"]
    func collect(_ thing: any XCUIElementSnapshot, in part: Int) {
      var part = part
      // iOS lets the question's own list run on under its buttons.
      let kinds: [XCUIElement.ElementType] = [.staticText, .button, .switch, .slider] + (isAsking ? [] : [.scrollView])
      if kinds.contains(thing.elementType), part > 0 || !drawn.contains(thing.label) {
        parts[part].items.append((thing.label, thing.frame))
      }
      if thing.elementType == .scrollView {
        parts.append((thing.frame.insetBy(dx: 0, dy: -10_000), []))
        part = parts.count - 1
      }
      for child in thing.children { collect(child, in: part) }
    }
    // All of it at one moment. What lies behind the question is out of reach.
    let all = try isAsking ? app.alerts.firstMatch.snapshot() : app.snapshot()
    parts.append((all.frame, []))
    collect(all, in: 0)
    // Letters end well inside their lines, and a switch sticks out of its row a little.
    func isIn(_ inner: CGRect, _ outer: CGRect) -> Bool { outer.insetBy(dx: -3, dy: -3).contains(inner) }
    for (room, items) in parts {
      for (index, (name, frame)) in items.enumerated() {
        XCTAssert(isIn(frame, room), "\(screen): '\(name)' \(frame) is cut off")
        for (other, place) in items[(index + 1)...] where !isIn(frame, place) && !isIn(place, frame) {
          XCTAssert(
            frame.insetBy(dx: 2, dy: 2).intersection(place.insetBy(dx: 2, dy: 2)).isEmpty,
            "\(screen): '\(name)' \(frame) is over '\(other)' \(place)")
        }
      }
    }
  }

  /// Words that the edges of a list hide, wholly or in part, in Controls or in iOS's own question.
  /// The audit measures them against what it sees there.
  @MainActor private func isUnderAnEdge(_ element: XCUIElement) -> Bool {
    let question = app.alerts.firstMatch
    let isAsking = question.exists && element.elementType == .staticText
    let isListed = app.buttons["Done"].exists && !["Controls", "Done"].contains(element.label)
    guard isAsking || isListed else { return false }
    return !(isAsking ? question : app).scrollViews.firstMatch.frame.contains(element.frame)
  }

  /// Everything the audit finds, in words. It is asked again when it doesn't finish, as on a busy Mac.
  @MainActor private func findings(_ kinds: XCUIAccessibilityAuditType) throws -> [String] {
    var found: [String] = []
    for turn in 1...5 {
      do {
        found = []
        try app.performAccessibilityAudit(for: kinds) { issue in
          if issue.auditType == .contrast, let element = issue.element, self.isUnderAnEdge(element) { return true }
          let name = issue.element.map { "\($0.elementType.rawValue) '\($0.label)' \($0.frame)" } ?? "nothing"
          found.append("\(issue.compactDescription) \(name): \(issue.detailedDescription)")
          return true
        }
        break
      } catch let error as NSError where error.domain == "com.apple.xcode.xctest.accessibilityAudit" && turn < 5 {
        // Its contrast check never ends while a list is at certain places, so the list moves a little.
        guard app.buttons["Done"].exists else { continue }
        let edge = app.scrollViews.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.02, dy: 0.5))
        edge.press(
          forDuration: 0.1, thenDragTo: edge.withOffset(CGVector(dx: 0, dy: 30)), withVelocity: .slow,
          thenHoldForDuration: 0.1)
      }
    }
    return found
  }

  @MainActor private func audit(_ settings: [String] = [], isSideways: Bool = false) throws {
    var found: [String] = []
    // These two change the text size, which moves a scrolled list, so the others look first.
    let sizes: XCUIAccessibilityAuditType = [.dynamicType, .textClipped]
    try eachScreen(
      settings, isSideways: isSideways,
      { screen in found += try self.findings(.all.subtracting(sizes)).map { "\(screen): \($0)" } },
      { screen in found += try self.findings(sizes).map { "\(screen): \($0)" } })
    XCTAssert(found.isEmpty, "\n" + found.joined(separator: "\n"))
  }

  // MARK: More contrast and less motion

  @MainActor func testMoreContrastAndAPhoneThatCannotDrawShowTheFlatController() {
    for (argument, isFlat) in [("", 0), ("-more-contrast", 1), ("-cannot-draw", 1)] {
      open(argument)
      waitUntilPlaying()
      if isFlat == 0 { wait("the finished one is drawn") { self.report("drawn") > 0 } }
      wait("\(argument) flat is \(isFlat)") { self.report("flat") == isFlat }
      let start = report("x")
      app.buttons["Right"].press(forDuration: 0.3)
      wait("it plays all the same") { self.report("x") > start }
      XCTAssertEqual(report("flat"), isFlat)
    }
  }

  /// Pictures with something on its way, for each thing done. A change that is there at once needs one of them.
  @MainActor private func movement(_ settings: String...) throws -> [String: Int] {
    app.launchArguments = ["-pretend-voiceover", "-pretend-controller"] + settings
    app.launchEnvironment["CARTRIDGE_SAVES"] = folder.path
    app.launch()
    waitUntilPlaying()
    wait("the controller is drawn") { self.report("drawn") > 0 }
    var moved: [String: Int] = [:]
    func see(_ name: String, _ act: () throws -> Void) rethrows {
      let before = report("moving") + report("fades")
      try act()
      Thread.sleep(forTimeInterval: 1.5)
      moved[name] = report("moving") + report("fades") - before
    }
    try see("a held key") { try voice("Right", "Hold") }
    try see("the pause") { try voice("Pause") }
    see("controls") {
      app.buttons["Controls"].tap()
      app.buttons["Done"].tap()
    }
    try see("the cartridge") { try voice("Cartridge", "Pull out") }
    try see("the cartridge going in") {
      try voice("Cartridge", "Press in")
      app.alerts.firstMatch.buttons["Keep playing"].tap()
    }
    see("a controller") {
      app.buttons["Attach"].tap()
      wait("the keys make room") { !self.app.buttons["Right"].exists }
    }
    see("a controller leaving") {
      app.buttons["Detach"].tap()
      wait("the keys are back") { self.app.buttons["Right"].exists }
    }
    return moved
  }

  @MainActor func testWithLessMotionEverythingIsAtItsEndAtOnce() throws {
    let usual = try movement(), less = try movement("-less-motion")
    for name in ["a held key", "the cartridge", "the cartridge going in", "a controller", "a controller leaving"] {
      XCTAssertGreaterThan(usual[name] ?? 0, 4, "\(name) moves: \(usual)")
    }
    for (name, count) in less { XCTAssertLessThanOrEqual(count, 2, "\(name): \(less)") }
  }

  @MainActor func testTheAuditPassesUpright() throws { try audit() }
  @MainActor func testTheAuditPassesSideways() throws { try audit(isSideways: true) }
  @MainActor func testTheAuditPassesAtTheLargestText() throws { try audit(Self.largest) }
  @MainActor func testTheAuditPassesAtTheLargestTextSideways() throws { try audit(Self.largest, isSideways: true) }
  @MainActor func testAtTheLargestTextNothingIsCutOffOrOverlaps() throws {
    continueAfterFailure = true
    for isSideways in [false, true] {
      try eachScreen(Self.largest, isSideways: isSideways) {
        try self.expectApart("\($0)\(isSideways ? ", sideways" : "")")
      }
    }
  }

  @MainActor func testAtTheLargestTextCancelIsNotBrokenInTwo() throws {
    app.launchArguments = ["-pretend-voiceover", "-attached"] + Self.largest
    app.launchEnvironment["CARTRIDGE_SAVES"] = folder.path
    app.launch()
    waitUntilPlaying()
    wait("the keys make room") { !self.app.buttons["Right"].exists }
    try voice("Pause")
    app.buttons["Controls"].tap()
    XCTAssert(app.buttons["Done"].waitForExistence(timeout: 60))
    try lookAtTheWait { _ in
      XCTAssertEqual(app.buttons["Cancel"].frame.height, app.buttons["Done"].frame.height, accuracy: 2)
    }
  }

  @MainActor func testTheAuditPassesWithMoreContrast() throws { try audit(["-more-contrast"]) }
}
