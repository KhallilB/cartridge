import CartridgeKit
import CryptoKit
import Dispatch
import Foundation
import Testing

/// Writes another number to its save on every frame, at line 160.
let neverSettles = Data(
  madeUpGame([
    0xE3A0_0301, 0xE3A0_440E, 0xE3A0_5000, 0xE1D0_30B6, 0xE353_00A0, 0x1AFF_FFFC, 0xE285_5001, 0xE5C4_5000,
    0xE1D0_30B6, 0xE353_00A0, 0x0AFF_FFFC, 0xEAFF_FFF6,
  ]))

/// `batteryGame` writes 0x5A to its save while A is held.
@MainActor @Suite struct SessionSavingTests {
  private let folder = Folder()
  private let queue = DispatchQueue(label: "Saves in a test")
  private let game = Data(batteryGame)
  private let old = Data(repeating: 0x21, count: 32 * 1024)

  private func open() throws -> PretendScreen {
    PretendScreen(try GameSession(game: game, files: folder.files, savesOn: queue))
  }

  /// Lets the game change its save, then looks at it until it has settled and been written.
  private func playUntilKept(_ screen: PretendScreen) async throws {
    try await screen.play(5)
    for _ in 0..<2 { try await look(screen) }
  }

  /// Waits for the file too.
  private func look(_ screen: PretendScreen) async throws {
    try await screen.playToTheNextLook()
    queue.sync {}
  }

  /// Nothing is written until the test signals the gate. A broken session would hang, so it gives up after ten minutes.
  private func blockQueue() -> DispatchSemaphore {
    let gate = DispatchSemaphore(value: 0)
    queue.async { _ = gate.wait(timeout: .now() + 600) }
    return gate
  }

  /// What the phone has, as if the app had just died.
  private func onDisk() throws -> SaveFiles.Loaded { try folder.files.load(gameSHA256: Data(count: 32)) }

  @Test func aSaveMadeInPlaySurvivesWithoutLeaving() async throws {
    let first = try open()
    first.session.resume()
    first.session.input.touch(.a, at: 0)
    try await first.play(250)  // two looks at a steady 60 a second
    queue.sync {}
    #expect(folder.names == ["save"])

    let second = try open()
    second.session.resume()
    try await second.play(20)
    #expect(hasRead(0x5A, second))
    #expect(first.session.notice == nil && second.session.notice == nil)
  }

  @Test func fastPlayKeepsASaveAsManyFramesAfterItAsUsual() async throws {
    let screen = try open()
    screen.session.speed = 4
    screen.session.resume()
    screen.session.input.touch(.a, at: 0)
    try await screen.play(65)  // about 260 frames in one second
    queue.sync {}
    #expect(folder.names == ["save"])
  }

  @Test func anUnchangedSaveIsNotWrittenAgain() async throws {
    try folder.files.write(save: old, number: 1)
    let screen = try open()
    screen.session.resume()
    try await playUntilKept(screen)
    #expect(try onDisk().number == 1, "it was on the phone already")
    screen.session.input.touch(.a, at: screen.time)
    try await playUntilKept(screen)
    #expect(try onDisk().number == 2)
    try await playUntilKept(screen)
    #expect(try onDisk().number == 2)
    screen.session.leaveForeground()
    screen.session.resume()
    let left = folder.bytes("save")
    try await playUntilKept(screen)
    let isUntouched = left != nil && folder.bytes("save") == left
    #expect(isUntouched, "leaving had written it")
  }

  @Test func aSaveMadeInPlayBeatsTheMomentFromBefore() async throws {
    try folder.files.write(save: old, number: 1)
    let first = try open()
    first.session.resume()
    try await first.play(20)
    first.session.leaveForeground()
    first.session.resume()
    first.session.input.touch(.a, at: first.time)
    try await playUntilKept(first)
    #expect(folder.names == ["moment", "save"])

    let second = try open()
    second.session.resume()
    try await second.play(20)
    #expect(hasRead(0x5A, second))
  }

  @Test func leavingDuringAWriteEndsWithTheNewestSave() async throws {
    try folder.files.write(save: old, number: 1)
    let game = Data(pokeGame(atBoot: [Poke(1, 0x11)], onA: [Poke(1, 0x22)]))
    let screen = PretendScreen(try GameSession(game: game, files: folder.files, savesOn: queue))
    screen.session.resume()
    try await screen.play(5)
    try await look(screen)
    let gate = blockQueue()
    defer { gate.signal() }
    try await screen.playToTheNextLook()
    // The first change is waiting to be written, and the game plays on.
    screen.session.input.touch(.a, at: screen.time)
    try await screen.play(10)
    DispatchQueue.global().asyncAfter(deadline: .now() + 0.1) { gate.signal() }
    screen.session.leaveForeground()
    let left = try onDisk()
    #expect(left.number == 3 && left.save?[1] == 0x22, "both are on disk, in order")
    queue.sync {}
    let isTheSame = try onDisk().save == left.save
    #expect(isTheSame, "nothing older lands after it")
    #expect(screen.session.notice == nil)
  }

  @Test func aSessionThatEndsDuringAWriteStillKeepsTheSave() async throws {
    weak var ended: GameSession?
    do {
      let screen = try open()
      ended = screen.session
      screen.session.resume()
      screen.session.input.touch(.a, at: 0)
      try await screen.play(5)
      try await look(screen)
      let gate = blockQueue()
      // This runs before the session goes, so the write is still waiting when it does.
      defer { DispatchQueue.global().asyncAfter(deadline: .now() + 0.1) { gate.signal() } }
      try await screen.playToTheNextLook()
      #expect(folder.names.isEmpty, "the write is waiting")
    }
    #expect(ended == nil)
    #expect(try onDisk().save?.first == 0x5A, "ending waited for it")
  }

  @Test func aFailedWriteIsSaidAndTriedAgain() async throws {
    let screen = try open()
    let inTheWay = folder.url.appending(path: "save.new")
    try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
    screen.session.resume()
    screen.session.input.touch(.a, at: 0)
    try await playUntilKept(screen)
    try await waitUntil { screen.session.notice == .notKept }
    #expect(screen.session.state == .playing)
    try await screen.play(5)

    try FileManager.default.removeItem(at: inTheWay)
    try await playUntilKept(screen)
    #expect(try onDisk().save?.first == 0x5A)
    try await waitUntil { screen.session.notice == nil }
  }

  /// A write can fail after its file is already in place.
  @Test func afterAFailedWriteEvenTheSaveFromBeforeIsWrittenAgain() async throws {
    var before = old
    before[1] = 0x22
    try folder.files.write(save: before, number: 1)
    let game = Data(pokeGame(atBoot: [Poke(1, 0x11)], onA: [Poke(1, 0x22)]))
    let screen = PretendScreen(try GameSession(game: game, files: folder.files, savesOn: queue))
    let inTheWay = folder.url.appending(path: "save.new")
    try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
    screen.session.resume()
    try await playUntilKept(screen)
    try await waitUntil { screen.session.notice == .notKept }

    try FileManager.default.removeItem(at: inTheWay)
    screen.session.input.touch(.a, at: screen.time)
    try await playUntilKept(screen)
    let kept = try onDisk()
    let isWrittenAgain = kept.number > 1 && kept.save == before
    #expect(isWrittenAgain)
    try await waitUntil { screen.session.notice == nil }
  }

  @Test func aFailedWriteIsToldBeforeOlderNews() async throws {
    try folder.files.write(save: old, number: 1)
    try folder.damage("save")
    let screen = try open()
    #expect(screen.session.notice == .saveSetAside)
    try FileManager.default.createDirectory(
      at: folder.url.appending(path: "moment.new"), withIntermediateDirectories: true)
    screen.session.leaveForeground()
    #expect(screen.session.notice == .notKept)
    screen.session.dismiss(.notKept)
    #expect(screen.session.notice == .saveSetAside)
  }

  @Test func dismissingOldNewsNeverHidesAWarningThatJustCame() async throws {
    try folder.files.write(save: old, number: 1)
    try folder.damage("save")
    let screen = try open()
    let seen = try #require(screen.session.notice)
    try FileManager.default.createDirectory(
      at: folder.url.appending(path: "moment.new"), withIntermediateDirectories: true)
    screen.session.leaveForeground()
    screen.session.dismiss(seen)
    #expect(screen.session.notice == .notKept)
    screen.session.dismiss(.notKept)
    #expect(screen.session.notice == nil)
  }

  @Test func aDismissedFailureIsNotRepeatedEveryTwoSeconds() async throws {
    let screen = try open()
    try Data().write(to: folder.url)  // a file where the folder should go
    screen.session.resume()
    screen.session.input.touch(.a, at: 0)
    try await playUntilKept(screen)
    try await waitUntil { screen.session.notice == .notKept }
    screen.session.dismiss(.notKept)
    try await playUntilKept(screen)
    await MainActor.run {}
    #expect(screen.session.notice == nil)
    screen.session.leaveForeground()
    #expect(screen.session.notice == .notKept, "leaving is worth another warning")
  }

  @Test(arguments: [.person, .tray, .controllerLeft] as [PauseReason])
  func pausingKeepsTheGameOnce(reason: PauseReason) async throws {
    let screen = try open()
    screen.session.resume()
    screen.session.input.touch(.a, at: 0)
    try await screen.play(30)
    screen.session.pause(reason)
    queue.sync {}
    #expect(folder.names == ["moment", "save"], "long before the first look at the save")
    let kept = try folder.files.load(gameSHA256: Data(SHA256.hash(data: game)))
    #expect(kept.number == 1 && kept.save?.first == 0x5A)
    #expect(kept.moment != nil && kept.moment?.save == kept.save)

    try await screen.refreshPaused(180)
    screen.session.pause(.leftApp)
    screen.session.resume()
    try await screen.play(30)
    queue.sync {}
    #expect(try onDisk().number == 1, "nothing more while paused, and the pause doesn't count as play")
  }

  @Test func pausingDoesNotWaitForTheFiles() async throws {
    let screen = try open()
    screen.session.resume()
    try await screen.play(5)
    let gate = blockQueue()
    screen.session.pause(.person)
    #expect(folder.names.isEmpty)
    gate.signal()
    queue.sync {}
    #expect(folder.names == ["moment", "save"])
  }

  @Test func leavingStraightAfterAPauseEndsWithTheNewestSave() async throws {
    let game = Data(pokeGame(atBoot: [Poke(1, 0x11)], onA: [Poke(1, 0x22)]))
    let screen = PretendScreen(try GameSession(game: game, files: folder.files, savesOn: queue))
    screen.session.resume()
    try await screen.play(5)
    let gate = blockQueue()
    defer { gate.signal() }
    screen.session.pause(.person)
    // The older files are waiting to be written, and the game plays on.
    screen.session.resume()
    screen.session.input.touch(.a, at: screen.time)
    try await screen.play(10)
    DispatchQueue.global().asyncAfter(deadline: .now() + 0.1) { gate.signal() }
    screen.session.pause(.person)
    screen.session.leaveForeground()
    let left = try folder.files.load(gameSHA256: Data(SHA256.hash(data: game)))
    #expect(left.save?[1] == 0x22 && left.moment?.save[1] == 0x22)
    queue.sync {}
    let isTheSame = try onDisk().save == left.save && onDisk().number == left.number
    #expect(isTheSame, "nothing older lands after it")
  }

  @Test func aPauseThatCantBeKeptIsSaid() async throws {
    let screen = try open()
    try FileManager.default.createDirectory(
      at: folder.url.appending(path: "moment.new"), withIntermediateDirectories: true)
    screen.session.resume()
    try await screen.play(5)
    screen.session.pause(.person)
    try await waitUntil { screen.session.notice == .notKept }
  }

  @Test(arguments: [true, false])
  func failingToRewriteASaveThatIsOnThePhoneAlreadyIsNoNews(byLeaving: Bool) async throws {
    try folder.files.write(save: old, number: 1)
    let screen = try open()
    screen.session.resume()
    try await screen.play(5)
    try FileManager.default.createDirectory(
      at: folder.url.appending(path: "save.new"), withIntermediateDirectories: true)
    if byLeaving { screen.session.leaveForeground() } else { screen.session.pause(.person) }
    queue.sync {}
    #expect(folder.names.contains("moment"))
    // After the news of the pause, which was sent before this.
    await Task { @MainActor in }.value
    #expect(screen.session.notice == nil)
  }

  @Test func writingTheSaveDoesNotTakeBackTheNewsThatTheMomentFailed() async throws {
    let game = Data(pokeGame(atBoot: [Poke(1, 0x11)], onA: [Poke(1, 0x22)]))
    let screen = PretendScreen(try GameSession(game: game, files: folder.files, savesOn: queue))
    let inTheWay = folder.url.appending(path: "moment.new")
    try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
    screen.session.resume()
    try await screen.play(5)
    screen.session.pause(.person)
    try await waitUntil { screen.session.notice == .notKept }
    screen.session.resume()
    screen.session.input.touch(.a, at: screen.time)
    try await playUntilKept(screen)
    #expect(try onDisk().save?[1] == 0x22)
    try await screen.play(20)
    #expect(screen.session.notice == .notKept)

    screen.session.dismiss(.notKept)
    try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
    screen.session.pause(.person)
    try await waitUntil { screen.session.notice == .notKept }
    try FileManager.default.removeItem(at: inTheWay)
    screen.session.resume()
    try await screen.play()
    screen.session.pause(.person)
    try await waitUntil { screen.session.notice == nil }
  }

  @Test func aSaveStillBeingWrittenByTheGameWaitsUntilItSettles() async throws {
    let game = Data(pokeGame(atBoot: [Poke(1, 0x11)], onA: [Poke(1, 0x22)]))
    let screen = PretendScreen(try GameSession(game: game, files: folder.files, savesOn: queue))
    screen.session.resume()
    try await screen.play(5)
    try await look(screen)
    #expect(folder.names.isEmpty, "seen once")
    screen.session.input.touch(.a, at: screen.time)
    try await screen.play(5)
    try await look(screen)
    #expect(folder.names.isEmpty, "it changed again")
    try await look(screen)
    #expect(try onDisk().save?[1] == 0x22)
  }

  @Test func aLookDuringAWriteIsLeftForTheNextOne() async throws {
    let screen = try open()
    screen.session.resume()
    screen.session.input.touch(.a, at: 0)
    try await screen.play(5)
    let gate = blockQueue()
    try await screen.playToTheNextLook()
    try await screen.playToTheNextLook()
    gate.signal()
    queue.sync {}
    #expect(folder.names.isEmpty, "one look was taken, so nothing has agreed yet")
  }

  @Test func writingTheSaveAgainNeverBringsBackADismissedWarning() async throws {
    let game = Data(pokeGame(atBoot: [Poke(1, 0x11)], onA: [Poke(1, 0x22)]))
    let screen = PretendScreen(try GameSession(game: game, files: folder.files, savesOn: queue))
    let momentNew = folder.url.appending(path: "moment.new"), saveNew = folder.url.appending(path: "save.new")
    try FileManager.default.createDirectory(at: momentNew, withIntermediateDirectories: true)
    screen.session.resume()
    try await screen.play(5)
    screen.session.pause(.person)
    try await waitUntil { screen.session.notice == .notKept }
    try FileManager.default.createDirectory(at: saveNew, withIntermediateDirectories: true)
    screen.session.resume()
    screen.session.input.touch(.a, at: screen.time)
    try await playUntilKept(screen)
    await Task { @MainActor in }.value
    screen.session.dismiss(.notKept)
    try FileManager.default.removeItem(at: saveNew)
    try await playUntilKept(screen)
    await Task { @MainActor in }.value
    #expect(screen.session.notice == nil)
  }

  @Test func aSaveThatNeverSettlesIsWrittenAtTheFifthLook() async throws {
    let screen = PretendScreen(try GameSession(game: neverSettles, files: folder.files, savesOn: queue))
    screen.session.resume()
    try await screen.play()
    for number in 1...2 as ClosedRange<UInt64> {
      for _ in 0..<4 { try await look(screen) }
      #expect(try onDisk().number == number - 1)
      try await look(screen)
      #expect(try onDisk().number == number)
    }
  }

  @Test func leavingWritesASaveSeenForTheFirstTime() async throws {
    let screen = try open()
    screen.session.resume()
    screen.session.input.touch(.a, at: 0)
    try await screen.play(5)
    screen.session.leaveForeground()
    #expect(try onDisk().save?.first == 0x5A)
  }

  @Test func leavingWithRoomAgainTakesTheWarningBack() async throws {
    let screen = try open()
    let inTheWay = folder.url.appending(path: "moment.new")
    try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
    screen.session.leaveForeground()
    #expect(screen.session.notice == .notKept)
    try FileManager.default.removeItem(at: inTheWay)
    screen.session.leaveForeground()
    #expect(screen.session.notice == nil)
  }
}
