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
    // At the field's edge the dot rests as well, and a key still held would walk it back there.
    let edge = 160
    wait("it is pushed off the edge") {
      if self.report("x") >= edge { self.app.buttons["Push left"].tap() }
      return self.report("x") < edge
    }
    let place = restingX()
    XCTAssertLessThan(place, edge)
    app.buttons["Detach"].tap()
    XCTAssert(text("Your controller disconnected").waitForExistence(timeout: 60))
    try voice("Play on")
    waitUntilPlaying()
    XCTAssertFalse(isHeld("Right"))
    XCTAssertEqual(restingX(), place)
  }

  @MainActor func testAFingerOrVoiceOverTurnedOffLetsGoOfAHeldKey() throws {
    open("-pretend-voiceover")
    waitUntilPlaying()
    try holdRight()
    app.buttons["Right"].tap()
    wait("the finger let go of it") { !self.isHeld("Right") }
    try holdRight()
    try voice("VoiceOver", "Off")
    XCTAssertFalse(isHeld("Right"))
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

  /// The screens a player meets, each with how to get there.
  @MainActor private func eachScreen(
    _ settings: [String] = [], isSideways: Bool = false, _ look: @MainActor (String) throws -> Void
  ) throws {
    func start(_ arguments: String...) {
      XCUIDevice.shared.orientation = .portrait
      open(arguments + settings)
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
    try lookAtTheWait(look)

    app.terminate()
    try? FileManager.default.removeItem(at: folder)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    try Data("not a save".utf8).write(to: folder.appending(path: "save"))
    start()
    XCTAssert(text("Your save was damaged").waitForExistence(timeout: 60))
    try look("message")
    app.buttons["Pause"].tap()
    XCTAssert(app.buttons["Play on"].waitForExistence(timeout: 60))
    try look("paused with message")
    app.buttons["OK"].tap()
    XCTAssert(app.buttons["Controls"].waitForExistence(timeout: 60))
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

  @MainActor private func goToTheTop() {
    let row = app.switches["Haptics"].firstMatch
    wait("the top of the list") {
      let before = row.frame
      self.app.scrollViews.firstMatch.swipeDown(velocity: .fast)
      return row.frame == before
    }
  }

  /// A's row while it waits for a press.
  @MainActor private func lookAtTheWait(_ look: @MainActor (String) throws -> Void) rethrows {
    let row = app.buttons["A"], waiting = text("Press a button for A")
    goToTheTop()
    for _ in 0..<10 where !row.isHittable { app.scrollViews.firstMatch.swipeUp(velocity: .slow) }
    row.tap()
    XCTAssert(waiting.waitForExistence(timeout: 60))
    try look("waiting for a button")
    XCTAssert(waiting.exists)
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

  /// What one audit found, in words, and which things in a list it saw whole.
  private struct Findings {
    var words: [String] = []
    var inList: Set<String> = [], whole: Set<String> = []

    mutating func add(_ next: Findings) {
      words += next.words
      inList.formUnion(next.inList)
      whole.formUnion(next.whole)
    }
  }

  /// Everything with words in the list of Controls or of iOS's question: its kind, its words and which of those alike
  /// it is. An edge can hide it, wholly or in part.
  @MainActor private func listed() throws -> [String: (frame: CGRect, isWhole: Bool)] {
    let question = app.alerts.firstMatch, more = app.images["More below"]
    guard question.exists || app.buttons["Done"].exists else { return [:] }
    var (things, counts) = ([String: (CGRect, Bool)](), [String: Int]())
    for list in (question.exists ? question : app).scrollViews.allElementsBoundByIndex {
      var open = list.frame.insetBy(dx: -1, dy: -1)
      if more.exists { open.size.height = more.frame.minY - open.minY }
      func collect(_ thing: any XCUIElementSnapshot) {
        if [.staticText, .button, .switch, .slider, .image].contains(thing.elementType), !thing.label.isEmpty {
          let name = Self.name(thing.elementType, thing.label)
          counts[name, default: 0] += 1
          things["\(name) \(counts[name]!)"] = (thing.frame, open.contains(thing.frame))
        }
        for child in thing.children { collect(child) }
      }
      collect(try list.snapshot())
    }
    return things
  }

  private static func name(_ kind: XCUIElement.ElementType, _ label: String) -> String { "\(kind.rawValue) '\(label)'" }

  /// It is asked again when it doesn't finish, as on a busy Mac.
  /// What an edge hides is measured against the edge, so that is passed over and must be seen whole elsewhere.
  @MainActor private func findings(_ kinds: XCUIAccessibilityAuditType) throws -> Findings {
    for turn in 1...5 {
      let things = try listed()
      let hidden = things.filter { !$0.value.isWhole }
      var found = Findings()
      do {
        try app.performAccessibilityAudit(for: kinds) { issue in
          let name = issue.element.map { Self.name($0.elementType, $0.label) } ?? "nothing"
          let frame = issue.element?.frame ?? .null
          let isHidden = hidden.contains { thing, place in
            thing.hasPrefix("\(name) ") && place.frame.insetBy(dx: -1, dy: -1).contains(frame)
          }
          if issue.auditType == .contrast, isHidden { return true }
          found.words.append("\(issue.compactDescription) \(name) \(frame): \(issue.detailedDescription)")
          return true
        }
        found.inList = Set(things.keys)
        found.whole = found.inList.subtracting(hidden.keys)
        return found
      } catch let error as NSError where error.domain == "com.apple.xcode.xctest.accessibilityAudit" && turn < 5 {
        // Its contrast check never ends while a list is at certain places, so the list moves a little.
        if app.buttons["Done"].exists { scroll(by: 30) }
      }
    }
    return Findings()
  }

  /// Down is positive. It stops with the finger, under the title's first letter, where no slider is.
  /// Sideways the list's own edge lies beside the camera, and a finger there moves nothing.
  @MainActor private func scroll(by points: CGFloat) {
    let list = app.scrollViews.firstMatch
    let start = list.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: points > 0 ? 0.3 : 0.8))
    let title = app.staticTexts["Controls"].frame.minX
    drag(start.withOffset(CGVector(dx: title + 2 - list.frame.minX, dy: 0)), by: points)
  }

  @MainActor private func drag(_ start: XCUICoordinate, by points: CGFloat) {
    start.press(
      forDuration: 0.1, thenDragTo: start.withOffset(CGVector(dx: 0, dy: points)), withVelocity: .slow,
      thenHoldForDuration: 0.1)
  }

  /// Goes down the list of Controls until every row has passed the contrast check as a whole.
  @MainActor private func findingsInEveryRow() throws -> [String] {
    goToTheTop()
    var all = Findings()
    for _ in 0..<40 {
      all.add(try findings(.contrast))
      if all.whole == all.inList { return all.words }
      scroll(by: -app.scrollViews.firstMatch.frame.height / 2)
    }
    return all.words + neverWhole(all)
  }

  /// On a short phone iOS hides a button's edge in its question, so each of its lists is seen from both ends.
  @MainActor private func findingsInTheQuestion(_ first: Findings) throws -> [String] {
    var all = Findings(inList: first.inList, whole: first.whole)
    let lists = app.alerts.firstMatch.scrollViews
    for index in 0..<lists.count {
      for way in [1.0, -1] where all.whole != all.inList {
        let list = lists.element(boundBy: index)
        drag(list.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)), by: way * list.frame.height / 3)
        all.add(try findings(.contrast))
      }
    }
    return all.words + neverWhole(all)
  }

  private func neverWhole(_ found: Findings) -> [String] {
    found.inList.subtracting(found.whole).sorted().map { "\($0) was never seen whole" }
  }

  @MainActor private func audit(_ settings: [String] = [], isSideways: Bool = false) throws {
    var found: [String] = []
    try eachScreen(settings, isSideways: isSideways) { screen in
      let first = try findings(.all.subtracting([.dynamicType, .textClipped]))
      var words = first.words
      // These two change the text size, which moves a scrolled list, so the others look first.
      words += try findings([.dynamicType, .textClipped]).words
      switch screen {
      case "waiting for a button":
        words += neverWhole(first).filter { $0.contains("Press a button") || $0.contains("Cancel") }
      // Sideways the largest words don't fit in iOS's own question. They are the same words as upright.
      case "question": if settings != Self.largest || !isSideways { words += try findingsInTheQuestion(first) }
      default: if app.buttons["Done"].exists { words += try findingsInEveryRow() }
      }
      found += words.map { "\(screen): \($0)" }
    }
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

  /// What less motion draws is tested in the package, with a clock of its own. Here the app asks for it.
  @MainActor func testWithLessMotionTheAppAsksForNone() throws {
    for isCalm in [false, true] {
      open(["-pretend-voiceover"] + (isCalm ? ["-less-motion"] : []))
      waitUntilPlaying()
      wait("the controller is told") { self.report("calm") == (isCalm ? 1 : 0) }
      try voice("Cartridge", "Pull out")
      XCTAssert(text("Press the cartridge in").waitForExistence(timeout: 60))
      try voice("Cartridge", "Press in")
      XCTAssert(app.alerts.firstMatch.waitForExistence(timeout: 60))
      app.alerts.firstMatch.buttons["Keep playing"].tap()
      waitUntilPlaying()
      if isCalm { XCTAssertEqual(report("fades"), 0) } else { wait("the dark fades in") { self.report("fades") > 0 } }
    }
  }

  @MainActor func testTheAuditPassesUpright() throws { try audit() }
  @MainActor func testTheAuditPassesSideways() throws { try audit(isSideways: true) }
  @MainActor func testTheAuditPassesAtTheLargestText() throws { try audit(Self.largest) }
  @MainActor func testTheAuditPassesAtTheLargestTextSideways() throws { try audit(Self.largest, isSideways: true) }
  @MainActor func testAtTheLargestTextNothingIsCutOffOrOverlaps() throws {
    continueAfterFailure = true
    for isSideways in [false, true] {
      try eachScreen(Self.largest, isSideways: isSideways) {
        try expectApart("\($0)\(isSideways ? ", sideways" : "")")
      }
    }
  }

  @MainActor func testAtTheLargestTextCancelIsNotBrokenInTwo() throws {
    open(["-pretend-voiceover", "-attached"] + Self.largest)
    waitUntilPlaying()
    wait("the keys make room") { !self.app.buttons["Right"].exists }
    try voice("Pause")
    app.buttons["Controls"].tap()
    XCTAssert(app.buttons["Done"].waitForExistence(timeout: 60))
    lookAtTheWait { _ in
      XCTAssertEqual(app.buttons["Cancel"].frame.height, app.buttons["Done"].frame.height, accuracy: 2)
    }
  }

  @MainActor func testTheAuditPassesWithMoreContrast() throws { try audit(["-more-contrast"]) }
}
