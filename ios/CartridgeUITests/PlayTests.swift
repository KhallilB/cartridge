import XCTest

/// Plays the made-up game as a person would. The app says where the game's white dot is.
final class PlayTests: XCTestCase {
  @MainActor private var app = XCUIApplication()
  /// This test's saves, on the Mac that runs the simulator.
  private let folder = FileManager.default.temporaryDirectory.appending(path: "saves-\(UUID().uuidString)")

  override func setUp() async throws { continueAfterFailure = false }

  override func tearDown() async throws { try? FileManager.default.removeItem(at: folder) }

  @MainActor private func open(_ arguments: String...) {
    app.launchArguments = arguments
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

  @MainActor private func report(_ name: String) -> Int {
    let words = (app.images["Game"].value as? String ?? "").split(separator: " ")
    return words.first { $0.hasPrefix("\(name)=") }.flatMap { Int($0.dropFirst(name.count + 1)) } ?? -1
  }

  @MainActor private func wait(_ what: String, _ isSo: @escaping @MainActor () -> Bool) {
    let met = expectation(for: NSPredicate { _, _ in MainActor.assumeIsolated(isSo) }, evaluatedWith: nil)
    met.expectationDescription = what
    wait(for: [met], timeout: 60)
  }

  @MainActor private func waitUntilPlaying() {
    let before = report("frames")
    wait("the game goes on") { self.report("frames") > max(before, 0) + 10 }
  }

  @MainActor private func text(_ words: String) -> XCUIElement {
    app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", words)).firstMatch
  }

  // MARK: Leaving

  @MainActor func testGoingHomeAndBackGoesOn() {
    open()
    waitUntilPlaying()
    let frames = report("frames")
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.activate()
    waitUntilPlaying()
    XCTAssertGreaterThan(report("frames"), frames, "the same game, not a new one")

    // Closed by iOS, and opened another day.
    XCUIDevice.shared.press(.home)
    XCTAssert(app.wait(for: .runningBackground, timeout: 60) || app.state == .runningBackgroundSuspended)
    app.terminate()
    app.launch()
    waitUntilPlaying()
  }

  // MARK: When a file is wrong

  @MainActor func testASaveThatCantBeReadIsSaidAndTriedAgain() throws {
    // A folder where the save should be can be opened but not read.
    let inTheWay = folder.appending(path: "save")
    try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
    open()
    XCTAssert(text("Your save can't be read").waitForExistence(timeout: 60))
    XCTAssertFalse(app.images["Game"].exists, "never without its save")
    app.buttons["Try again"].tap()
    XCTAssert(text("Your save can't be read").waitForExistence(timeout: 60))
    try FileManager.default.removeItem(at: inTheWay)
    app.buttons["Try again"].tap()
    waitUntilPlaying()
  }

  @MainActor func testADamagedSaveIsSaidUntilDismissed() throws {
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    try Data("not a save".utf8).write(to: folder.appending(path: "save"))
    open()
    XCTAssert(text("Your save was damaged").waitForExistence(timeout: 60))
    app.buttons["OK"].tap()
    XCTAssert(text("Your save was damaged").waitForNonExistence(timeout: 60))
    waitUntilPlaying()
  }
}
