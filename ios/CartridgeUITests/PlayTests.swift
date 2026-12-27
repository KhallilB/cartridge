import XCTest

/// Plays the made-up game as a person would. The app says where the game's white dot is.
final class PlayTests: XCTestCase {
  @MainActor var app = XCUIApplication()
  /// This test's saves, on the Mac that runs the simulator.
  let folder = FileManager.default.temporaryDirectory.appending(path: "saves-\(UUID().uuidString)")

  override func setUp() async throws { continueAfterFailure = false }

  override func tearDown() async throws { try? FileManager.default.removeItem(at: folder) }

  @MainActor func open(_ arguments: String...) { open(arguments) }

  /// Nothing in Controls ends by itself. The five seconds it waits for a button are tested in the package.
  @MainActor func open(_ arguments: [String]) {
    app.launchArguments = arguments + ["-long-wait"]
    app.launchEnvironment["CARTRIDGE_SAVES"] = folder.path
    app.launch()
  }

  @MainActor func testTheGameIsOnTheScreen() {
    open()
    waitUntilPlaying()
    wait("the white dot can be seen") { self.seesWhite(self.app.images["Game"].screenshot().image) }
  }

  /// The made-up game has a white dot, and nothing else in the picture's place is white.
  private func seesWhite(_ image: UIImage) -> Bool {
    guard let shot = image.cgImage else { return false }
    var pixels = [UInt8](repeating: 0, count: shot.width * shot.height * 4)
    pixels.withUnsafeMutableBytes { bytes in
      CGContext(
        data: bytes.baseAddress, width: shot.width, height: shot.height, bitsPerComponent: 8,
        bytesPerRow: shot.width * 4, space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)?
        .draw(shot, in: CGRect(x: 0, y: 0, width: shot.width, height: shot.height))
    }
    return stride(from: 0, to: pixels.count, by: 4).contains { pixels[$0..<$0 + 3].allSatisfy { $0 > 240 } }
  }

  // MARK: What the app says

  @MainActor func report(_ name: String) -> Int {
    number(name, in: app.images["Game"].value as? String ?? "")
  }

  /// What still runs without a game, when nothing but its news is on the screen.
  @MainActor private func reportWithoutAGame(_ name: String) -> Int {
    let line = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'asks='")).firstMatch
    return line.exists ? number(name, in: line.label) : -1
  }

  private func number(_ name: String, in line: String) -> Int {
    line.split(separator: " ").first { $0.hasPrefix("\(name)=") }.flatMap { Int($0.dropFirst(name.count + 1)) } ?? -1
  }

  @MainActor func wait(_ what: String, _ isSo: @escaping @MainActor () -> Bool) {
    let met = expectation(for: NSPredicate { _, _ in MainActor.assumeIsolated(isSo) }, evaluatedWith: nil)
    met.expectationDescription = what
    wait(for: [met], timeout: 60)
  }

  @MainActor func waitUntilPlaying() {
    XCTAssert(app.images["Game"].waitForExistence(timeout: 60))
    let before = report("frames")
    wait("the game goes on") { self.report("frames") > max(before, 0) + 10 }
  }

  @MainActor private func waitUntilHeard() {
    waitUntilPlaying()
    let before = report("helpings")
    wait("the speaker is given more sound") { self.report("helpings") > before + 10 }
  }

  /// The dot's place once the picture has caught up with the keys.
  @MainActor func restingX() -> Int {
    var place = report("x")
    for _ in 0..<20 {
      waitUntilPlaying()
      let next = report("x")
      if next == place { return place }
      place = next
    }
    XCTFail("the dot never stands still")
    return place
  }

  /// Nothing moves for as long as it takes to look twenty times.
  @MainActor func expectStandingStill() {
    let before = report("frames")
    for _ in 0..<20 { XCTAssertEqual(report("frames"), before) }
  }

  @MainActor func text(_ words: String) -> XCUIElement {
    app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", words)).firstMatch
  }

  /// By its upper edge, as the pretend controller's own buttons can lie over the rest of it.
  @MainActor func dismissTheMessage() {
    app.buttons["OK"].coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.1)).tap()
  }

  // MARK: Playing

  @MainActor func testHoldingRightOnTheScreenMovesTheDot() {
    open()
    waitUntilPlaying()
    let start = report("x")
    app.buttons["Right"].press(forDuration: 0.3)
    wait("the dot moves right") { self.report("x") > start }
  }

  /// Two sessions on one game's files would cost the player a save.
  @MainActor func testOpeningTwiceAtOnceMakesOneSession() {
    open("-open-twice")
    waitUntilPlaying()
    XCTAssertEqual(report("opened"), 1)
  }

  @MainActor func testTheKeysFollowThePhoneWhenItTurns() {
    open()
    waitUntilPlaying()
    XCUIDevice.shared.orientation = .landscapeLeft
    addTeardownBlock { @MainActor in XCUIDevice.shared.orientation = .portrait }
    wait("the picture is beside the keys") {
      self.app.images["Game"].frame.minX > self.app.buttons["Right"].frame.maxX
    }
    let (screen, picture) = (app.windows.firstMatch.frame, app.images["Game"].frame)
    XCTAssert(screen.contains(picture))
    for name in ["A", "B", "Select", "Start", "Right", "Left", "Up", "Down", "R", "L", "Pause"] {
      let key = app.buttons[name].frame
      XCTAssert(screen.contains(key) && !picture.intersects(key), "\(name) is on the screen, beside the picture")
    }
    let start = report("y")
    app.buttons["Up"].press(forDuration: 0.3)
    wait("the dot moves up") { self.report("y") < start }
  }

  @MainActor func testATypedKeyMovesTheDot() {
    open()
    waitUntilPlaying()
    let start = report("x")
    wait("the dot moves right") {
      self.app.typeKey(.rightArrow, modifierFlags: [])
      return self.report("x") > start
    }

    app.buttons["Pause"].tap()
    XCTAssert(text("Paused").waitForExistence(timeout: 60))
    wait("a typed key plays on") {
      self.app.typeKey(.rightArrow, modifierFlags: [])
      return !self.text("Paused").exists
    }
    waitUntilPlaying()
  }

  @MainActor func testAControllerMovesTheDotAndPausesWhenItLeaves() {
    open("-pretend-controller")
    waitUntilPlaying()
    let above = app.images["Game"].frame
    app.buttons["Attach"].tap()
    wait("the keys make room") { !self.app.buttons["Right"].exists }
    wait("the picture moves into their room") { self.app.images["Game"].frame.minY > above.minY }
    XCTAssert(app.buttons["Pause"].exists)
    let start = report("x")
    app.buttons["Hold Right"].tap()
    wait("the dot moves right") { self.report("x") > start }

    app.buttons["Detach"].tap()
    XCTAssert(text("Your controller disconnected").waitForExistence(timeout: 60))
    expectStandingStill()
    let end = report("x")
    app.images["Game"].tap()
    waitUntilPlaying()
    XCTAssertEqual(report("x"), end, "nothing is still held")
    XCTAssert(app.buttons["Right"].exists)
  }

  @MainActor func testBesideAControllerTheFirstTouchOnlyShowsTheDock() {
    open("-pretend-controller")
    waitUntilPlaying()
    app.buttons["Attach"].tap()
    wait("the keys make room") { !self.app.buttons["Right"].exists }
    XCTAssertEqual(report("peeks"), 0)
    app.buttons["Pause"].tap()
    wait("the dock comes up") { self.report("peeks") == 1 }
    waitUntilPlaying()
    // It goes again after three seconds, so a slow machine may need more than two taps.
    wait("the round key pauses") {
      if !self.text("Paused").exists { self.app.buttons["Pause"].tap() }
      return self.text("Paused").exists
    }
    expectStandingStill()
  }

  @MainActor func testTheSpeakerIsGivenTheGamesSound() {
    open()
    waitUntilHeard()
    app.buttons["Pause"].tap()
    XCTAssert(text("Paused").waitForExistence(timeout: 60))
    app.buttons["Play on"].tap()
    waitUntilHeard()
  }

  @MainActor func testTheControllerIsDrawnOnlyWhileItMoves() {
    /// Waits until it stops, while the game goes on.
    func expectRest() {
      wait("the controller is drawn") { self.report("drawn") > 0 }
      wait("the controller comes to rest") {
        let before = self.report("drawn")
        self.waitUntilPlaying()
        return self.report("drawn") == before
      }
    }
    open()
    waitUntilPlaying()
    expectRest()
    let before = report("drawn")
    app.buttons["A"].tap()
    wait("a key moves") { self.report("drawn") > before }
    expectRest()

    let drawn = report("drawn")
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.activate()
    wait("it is drawn again") { self.report("drawn") > drawn }
    expectRest()
  }

  /// The simulator can't be felt, so the app counts what it would have played.
  @MainActor func testKeysAndTheCartridgeAreFeltButNotBesideAController() {
    open("-pretend-controller")
    waitUntilPlaying()
    func felt() -> [Int] { ["presses", "releases", "knocks"].map(report) }
    XCTAssertEqual(felt(), [0, 0, 0], "nothing at launch")
    app.buttons["A"].press(forDuration: 0.3)
    wait("one tap down and one up") { felt() == [1, 1, 0] }
    pull(7)
    wait("a short pull ends with a knock") { felt() == [1, 1, 1] }

    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.activate()
    waitUntilPlaying()
    XCTAssertEqual(felt(), [1, 1, 1], "nothing as the app comes back")

    pullOut()
    app.buttons["Cartridge"].tap()
    app.alerts.firstMatch.buttons["Keep playing"].tap()
    waitUntilPlaying()
    XCTAssertEqual(felt(), [1, 1, 2], "once as it seats")

    app.buttons["Attach"].tap()
    wait("the keys make room") { !self.app.buttons["Right"].exists }
    app.buttons["Hold Right"].tap()
    app.images["Game"].tap()
    wait("the round key pauses") {
      if !self.text("Paused").exists { self.app.buttons["Pause"].tap() }
      return self.text("Paused").exists
    }
    XCTAssertEqual(felt(), [1, 1, 2], "nothing beside a controller")
  }

  // MARK: The controls as this player wants them

  /// The settings an earlier day left.
  func leave(controls: String) throws {
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    try Data(controls.utf8).write(to: folder.appending(path: "controls.json"))
  }

  @MainActor func testEachWayOfHoldingThePhoneHasItsOwnKeys() throws {
    open()
    waitUntilPlaying()
    let a = app.buttons["A"], approved = a.frame
    app.terminate()
    try leave(controls: #"{"upright": {"size": 0.9, "height": 0.1}, "sideways": {"size": 1.05}}"#)
    open()
    waitUntilPlaying()
    XCTAssertEqual(a.frame.width, approved.width * 0.9, accuracy: 0.5)
    XCTAssertGreaterThan(a.frame.midY, approved.midY + 4, "lower too")
    XCUIDevice.shared.orientation = .landscapeLeft
    addTeardownBlock { @MainActor in XCUIDevice.shared.orientation = .portrait }
    let unit = min(app.frame.width, app.frame.height) / 393
    wait("the keys turn with the phone") { abs(a.frame.width - 65.3 * unit * 1.05) < 0.5 }
    XCUIDevice.shared.orientation = .portrait
    wait("and back") { abs(a.frame.width - approved.width * 0.9) < 0.5 }
  }

  @MainActor func testHapticsStayOff() throws {
    try leave(controls: #"{"haptics": false}"#)
    open()
    waitUntilPlaying()
    let start = report("x")
    app.buttons["Left"].press(forDuration: 0.3)
    wait("the dot moves left") { self.report("x") < start }
    XCTAssertEqual(["presses", "releases"].map(report), [0, 0])
  }

  @MainActor func testAControllersButtonsDoWhatWasChosen() throws {
    try leave(controls: #"{"controllers": {"Touch Controller": {"keys": {"left": "right", "right": "left"}}}}"#)
    open("-pretend-controller")
    waitUntilPlaying()
    let start = report("x")
    app.buttons["Attach"].tap()
    wait("the keys make room") { !self.app.buttons["Right"].exists }
    app.buttons["Hold Right"].tap()
    wait("its right moves the dot left") { self.report("x") < start }
  }

  // MARK: Stopping

  @MainActor func testTheRoundKeyPausesAndAnyKeyPlaysOn() {
    open()
    waitUntilPlaying()
    app.buttons["Pause"].tap()
    XCTAssert(text("Paused").waitForExistence(timeout: 60))
    expectStandingStill()
    app.buttons["Play on"].tap()
    waitUntilPlaying()

    app.buttons["Pause"].tap()
    XCTAssert(text("press A to play on").waitForExistence(timeout: 60))
    app.buttons["A"].tap()
    waitUntilPlaying()
    XCTAssertFalse(text("Paused").exists)
  }

  @MainActor func testAnotherFingerNeverUndoesThePause() {
    open()
    waitUntilPlaying()
    // Two fingers land in one touch event.
    app.buttons["Pause"].pinch(withScale: 1.2, velocity: 1)
    XCTAssert(text("Paused").waitForExistence(timeout: 60))
    expectStandingStill()
  }

  @MainActor func testGoingHomeAndBackGoesOn() {
    open()
    waitUntilPlaying()
    let start = report("x")
    app.buttons["Left"].press(forDuration: 0.3)
    wait("the dot moves left") { self.report("x") < start }
    let (place, frames) = (restingX(), report("frames"))
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.activate()
    waitUntilPlaying()
    XCTAssertEqual(report("x"), place)
    XCTAssertGreaterThan(report("frames"), frames, "the same game, not a new one")

    // Closed by iOS, and opened another day.
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.terminate()
    app.launch()
    waitUntilPlaying()
    XCTAssertEqual(report("x"), place)
  }

  @MainActor func testAPauseByThePlayerOutlastsGoingHome() {
    open()
    waitUntilPlaying()
    app.buttons["Pause"].tap()
    XCTAssert(text("Paused").waitForExistence(timeout: 60))
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.activate()
    XCTAssert(text("Paused").waitForExistence(timeout: 60))
    expectStandingStill()
  }

  @MainActor func testAControllerThatLeftWhileAwayPausesAndSaysSo() {
    open("-pretend-controller")
    waitUntilPlaying()
    app.buttons["Attach"].tap()
    wait("the keys make room") { !self.app.buttons["Right"].exists }
    app.buttons["Detach when away"].tap()
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.activate()
    XCTAssert(text("Your controller disconnected").waitForExistence(timeout: 60))
    expectStandingStill()
    app.images["Game"].tap()
    waitUntilPlaying()
  }

  @MainActor func testAControllerThatCameBackWhileAwayPlaysOn() {
    open("-pretend-controller")
    waitUntilPlaying()
    app.buttons["Attach"].tap()
    wait("the keys make room") { !self.app.buttons["Right"].exists }
    app.buttons["Detach when away"].tap()
    app.buttons["Come back too"].tap()
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.activate()
    waitUntilPlaying()
    XCTAssertFalse(app.buttons["Right"].exists, "the controller is back")
  }

  // MARK: The cartridge

  /// Pulls the cartridge up by as many points, or down when it is less than 0.
  @MainActor private func pull(_ points: CGFloat) {
    let start = app.buttons["Cartridge"].coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.6))
    start.press(forDuration: 0.1, thenDragTo: start.withOffset(CGVector(dx: 0, dy: -points)))
  }

  @MainActor private func pullOut() {
    pull(60)
    XCTAssert(text("Press the cartridge in").waitForExistence(timeout: 60))
    XCTAssertEqual(app.buttons["Cartridge"].value as? String, "Out")
  }

  @MainActor func testAShortPullSpringsBackAndTheGameGoesOn() {
    open()
    waitUntilPlaying()
    let drawn = report("drawn")
    // Less than 5 is a tap. From 10 on it stays out, or 9 on the smallest iPhone.
    pull(7)
    wait("the cartridge moves") { self.report("drawn") > drawn }
    waitUntilPlaying()
    XCTAssertEqual(app.buttons["Cartridge"].value as? String, "In its dock")
    XCTAssertFalse(text("Paused").exists || app.alerts.firstMatch.exists)
  }

  @MainActor func testPullingTheCartridgeOutPausesAndKeepPlayingGoesOn() {
    open()
    waitUntilPlaying()
    let middle = report("x")
    app.buttons["Right"].press(forDuration: 0.3)
    wait("the dot moves right") { self.report("x") > middle }
    let place = restingX()
    pullOut()
    app.images["Game"].tap()
    app.buttons["A"].tap()
    app.buttons["Play on"].tap()
    expectStandingStill()
    XCTAssert(text("Press the cartridge in").exists, "nothing plays on while it is out")

    app.buttons["Cartridge"].tap()
    let question = app.alerts.firstMatch
    XCTAssert(question.waitForExistence(timeout: 60))
    expectStandingStill()
    question.buttons["Keep playing"].tap()
    waitUntilPlaying()
    XCTAssertEqual(report("x"), place)
    XCTAssertEqual(app.buttons["Cartridge"].value as? String, "In its dock")
  }

  @MainActor func testStartAgainStartsFromTheSave() {
    /// Holds Select, which shows the number the game has saved.
    func saved() -> Int {
      app.buttons["Select"].press(forDuration: 0.5)
      return report("blocks")
    }
    open()
    waitUntilPlaying()
    let middle = report("x")
    app.buttons["Start"].press(forDuration: 0.2)
    app.buttons["Start"].press(forDuration: 0.2)
    wait("the game saves") { saved() == 2 }
    // While the game plays, only a save that is surely whole is written.
    wait("the save is whole") { self.numberOnDisk == 2 }
    app.buttons["Right"].press(forDuration: 0.3)
    wait("the dot moves right") { self.report("x") > middle }

    pullOut()
    pull(-60)
    let question = app.alerts["Start again from your last save?"]
    XCTAssert(question.waitForExistence(timeout: 60))
    XCTAssert(question.staticTexts["Anything since that save is lost."].exists)
    question.buttons["Start again"].tap()
    waitUntilPlaying()
    XCTAssertEqual(report("x"), middle, "it has started again")
    wait("the save is there") { saved() == 2 }
  }

  /// The number the made-up game has saved, in the file. It is the first byte after the file's own 48.
  private var numberOnDisk: UInt8? {
    (try? Data(contentsOf: folder.appending(path: "save"))).flatMap { $0.count > 48 ? $0[48] : nil }
  }

  @MainActor func testASaveThatMayBeHalfMadeIsNotPromised() throws {
    open()
    waitUntilPlaying()
    app.buttons["Start"].press(forDuration: 0.2)
    wait("the save is written") { self.numberOnDisk == 1 }
    app.terminate()
    // Left like this, nothing can tell whether the newer one was finished.
    let save = folder.appending(path: "save"), moment = folder.appending(path: "moment")
    try FileManager.default.copyItem(at: save, to: folder.appending(path: "save.before"))
    if FileManager.default.fileExists(atPath: moment.path) { try FileManager.default.removeItem(at: moment) }
    app.launch()
    waitUntilPlaying()
    expectTheQuestionToPromiseNothing()

    // Nothing on disk says so now, so only the game before can tell the new one, even after a start that fails.
    try FileManager.default.removeItem(at: folder.appending(path: "save.before"))
    let aside = folder.appending(path: "aside")
    try FileManager.default.moveItem(at: save, to: aside)
    try FileManager.default.createDirectory(at: save, withIntermediateDirectories: true)
    app.alerts.firstMatch.buttons["Start again"].tap()
    XCTAssert(text("Your save can't be read").waitForExistence(timeout: 60))
    try FileManager.default.removeItem(at: save)
    try FileManager.default.moveItem(at: aside, to: save)
    app.buttons["Try again"].tap()
    waitUntilPlaying()
    expectTheQuestionToPromiseNothing()
  }

  @MainActor private func expectTheQuestionToPromiseNothing() {
    pullOut()
    app.buttons["Cartridge"].tap()
    let question = app.alerts["Start again from your last save?"]
    XCTAssert(question.waitForExistence(timeout: 60))
    XCTAssert(
      question.staticTexts[
        "The game may still be saving, and that save could be lost. Keep playing for a few seconds first."
      ].exists)
    XCTAssertEqual(question.buttons.allElementsBoundByIndex.map(\.label), ["Keep playing", "Start again"])
  }

  @MainActor func testLeavingDuringTheQuestionKeepsItAndTheGameWaits() {
    open()
    waitUntilPlaying()
    pullOut()
    app.buttons["Cartridge"].tap()
    let question = app.alerts.firstMatch
    XCTAssert(question.waitForExistence(timeout: 60))
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.activate()
    XCTAssert(question.waitForExistence(timeout: 60))
    expectStandingStill()
    question.buttons["Keep playing"].tap()
    waitUntilPlaying()
    XCTAssertFalse(app.alerts.firstMatch.exists, "it asks once")
  }

  @MainActor func testWithoutASaveItStartsAgainFromTheBeginning() {
    open()
    waitUntilPlaying()
    pullOut()
    app.buttons["Cartridge"].tap()
    XCTAssert(app.alerts["Start again from the beginning?"].waitForExistence(timeout: 60))
  }

  @MainActor func testLeavingWhileTheCartridgeIsOutPutsItHomeAndStaysPaused() {
    open()
    waitUntilPlaying()
    pullOut()
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.activate()
    XCTAssert(text("press A to play on").waitForExistence(timeout: 60))
    XCTAssertEqual(app.buttons["Cartridge"].value as? String, "In its dock")
    XCTAssertFalse(app.alerts.firstMatch.exists)
    expectStandingStill()
    app.images["Game"].tap()
    waitUntilPlaying()
  }

  @MainActor func testBesideAControllerTheCartridgeStaysUpWhileItIsOut() {
    open("-pretend-controller")
    waitUntilPlaying()
    app.buttons["Attach"].tap()
    wait("the keys make room") { !self.app.buttons["Right"].exists }
    // The first pull may only bring the dock up.
    wait("the cartridge comes out") {
      if !self.text("Press the cartridge in").exists { self.pull(60) }
      return self.text("Press the cartridge in").exists
    }
    app.buttons["Hold Right"].tap()
    expectStandingStill()
    Thread.sleep(forTimeInterval: 4)  // longer than the dock stays up by itself
    app.buttons["Cartridge"].tap()
    XCTAssert(app.alerts.firstMatch.waitForExistence(timeout: 60), "the first touch reached it")
  }

  // MARK: Starting again

  @MainActor func testStartingAgainTenTimesLeavesNothingBehind() {
    open("-pretend-controller")
    waitUntilPlaying()
    wait("the controller is drawn") { self.report("drawn") > 0 }
    let (threads, middle) = (report("threads"), report("x"))
    XCTAssertGreaterThan(threads, 0)
    for _ in 0..<10 {
      app.buttons["Right"].press(forDuration: 0.3)
      wait("the dot moves right") { self.report("x") > middle }
      app.buttons["Start again"].tap()
      wait("the game starts from its beginning") { self.report("x") == middle }
    }
    waitUntilHeard()
    wait("the earlier games' threads end") { self.report("threads") == threads }
    wait("the earlier games' sound ends") { self.report("speakers") == 1 }
  }

  /// Holds Right until the dot has moved, and pauses.
  @MainActor private func moveAndPause() -> Int {
    waitUntilPlaying()
    let middle = report("x")
    app.buttons["Right"].press(forDuration: 0.3)
    wait("the dot moves right") { self.report("x") > middle }
    app.buttons["Pause"].tap()
    XCTAssert(text("Paused").waitForExistence(timeout: 60))
    return middle
  }

  @MainActor func testAGameThatCantBeKeptNeverStartsAgain() throws {
    open("-pretend-controller")
    _ = moveAndPause()
    let place = report("x")
    let inTheWay = folder.appending(path: "moment.new")
    try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
    app.buttons["Start again"].tap()
    XCTAssert(text("Your progress isn't being saved").waitForExistence(timeout: 60))
    app.buttons["Play on"].tap()
    waitUntilPlaying()
    XCTAssertEqual(report("x"), place, "the same game goes on")
  }

  @MainActor func testStartingAgainThatFailsCanBeTriedAgain() throws {
    open("-pretend-controller")
    let middle = moveAndPause()
    // A folder where the save should be can be opened but not read.
    let save = folder.appending(path: "save"), aside = folder.appending(path: "aside")
    wait("the pause is kept") { FileManager.default.fileExists(atPath: save.path) }
    try FileManager.default.moveItem(at: save, to: aside)
    try FileManager.default.createDirectory(at: save, withIntermediateDirectories: true)
    app.buttons["Start again"].tap()
    XCTAssert(text("Your save can't be read").waitForExistence(timeout: 60))
    try FileManager.default.removeItem(at: save)
    try FileManager.default.moveItem(at: aside, to: save)
    app.buttons["Try again"].tap()
    waitUntilPlaying()
    XCTAssertEqual(report("x"), middle, "from its beginning, not from where it was")
  }

  @MainActor func testAfterAFailedStartNothingFollowsTheScreen() throws {
    open("-pretend-controller")
    _ = moveAndPause()
    // A folder where the save should be can be opened but not read.
    let save = folder.appending(path: "save")
    wait("the pause is kept") { FileManager.default.fileExists(atPath: save.path) }
    app.buttons["Play on"].tap()
    waitUntilPlaying()
    try FileManager.default.removeItem(at: save)
    try FileManager.default.createDirectory(at: save, withIntermediateDirectories: true)
    app.buttons["Start again"].tap()
    XCTAssert(text("Your save can't be read").waitForExistence(timeout: 60))
    wait("nothing follows the screen") { self.reportWithoutAGame("links") == 0 }
    leaveAndSeeThatNothingFollowsTheScreen()
    try FileManager.default.removeItem(at: save)
    app.buttons["Try again"].tap()
    waitUntilPlaying()
  }

  /// Leaving and coming back each make both threads ask, so the app must have dealt with both.
  @MainActor private func leaveAndSeeThatNothingFollowsTheScreen() {
    let before = reportWithoutAGame("asks")
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.activate()
    wait("both threads have asked twice") { self.reportWithoutAGame("asks") >= before + 4 }
    wait("nothing follows the screen after coming back") { self.reportWithoutAGame("links") == 0 }
  }

  // MARK: When a file is wrong

  @MainActor func testASaveThatCantBeReadIsSaidAndTriedAgain() throws {
    // A folder where the save should be can be opened but not read.
    let inTheWay = folder.appending(path: "save")
    try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
    open("-pretend-controller")
    XCTAssert(text("Your save can't be read").waitForExistence(timeout: 60))
    XCTAssertFalse(app.images["Game"].exists, "never without its save")
    wait("both threads have started") { self.reportWithoutAGame("asks") >= 3 }
    leaveAndSeeThatNothingFollowsTheScreen()
    app.buttons["Try again"].tap()
    XCTAssert(text("Your save can't be read").waitForExistence(timeout: 60))
    try FileManager.default.removeItem(at: inTheWay)
    app.buttons["Try again"].tap()
    waitUntilPlaying()
  }

  @MainActor func testADamagedSaveIsSaidUntilDismissed() throws {
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    try Data("not a save".utf8).write(to: folder.appending(path: "save"))
    open("-pretend-controller")
    XCTAssert(text("Your save was damaged").waitForExistence(timeout: 60))
    let middle = moveAndPause()
    app.buttons["Start again"].tap()
    wait("the game starts from its beginning") { self.report("x") == middle }
    XCTAssert(text("Your save was damaged").exists)
    dismissTheMessage()
    XCTAssert(text("Your save was damaged").waitForNonExistence(timeout: 60))
    waitUntilPlaying()
  }
}
