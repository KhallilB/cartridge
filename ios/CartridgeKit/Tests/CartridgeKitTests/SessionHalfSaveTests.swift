import CartridgeKit
import CryptoKit
import Dispatch
import Foundation
import Testing

/// Saves in two steps: byte 1 once A is held, then byte 2 once B is. The next save is 0x11 higher.
private let twoStepSaver = Data(
  madeUpGame([
    0xE3A0_040E, 0xE5D0_1000, 0xE3A0_4301, 0xE284_4E13, 0xE3A0_1022, 0xE1D4_50B0, 0xE315_0001, 0x1AFF_FFFC,
    0xE5C0_1001, 0xE1D4_50B0, 0xE315_0002, 0x1AFF_FFFC, 0xE5C0_1002, 0xE281_1011, 0xEAFF_FFF5,
  ]))
/// Another version of it, which can't go on from its moments.
private let otherVersion = twoStepSaver + [0]

private func save(_ first: UInt8, _ second: UInt8) -> Data {
  Data([0x21, first, second]) + Data(repeating: 0x21, count: 32 * 1024 - 3)
}

private let good: [UInt8] = [0x11, 0x11], half: [UInt8] = [0x22, 0x11], whole: [UInt8] = [0x22, 0x22]

/// A game that is partway through saving when the app stops it.
@MainActor @Suite struct SessionHalfSaveTests {
  private let folder = Folder()
  private let queue = DispatchQueue(label: "Saves in a test")

  private func open(_ game: Data = twoStepSaver) throws -> PretendScreen {
    let screen = PretendScreen(try GameSession(game: game, files: folder.files, savesOn: queue))
    screen.session.resume()
    return screen
  }

  /// Opens the game with a good save on the phone and stops partway through the next one.
  private func openMidSave() async throws -> PretendScreen {
    try folder.files.write(save: save(0x11, 0x11), number: 1)
    let screen = try open()
    try await screen.play(5)
    try await step(.a, screen)
    return screen
  }

  private func step(_ key: KeySet, _ screen: PretendScreen) async throws {
    screen.session.input.touch(key, at: screen.time)
    try await screen.play(10)
  }

  /// Lets go of the key held at the pause, or the next one wouldn't count.
  private func goOn(_ screen: PretendScreen) async throws {
    screen.session.resume()
    screen.session.input.touch([], at: screen.time)
    try await screen.play()
  }

  private func look(_ screen: PretendScreen, times: Int = 2) async throws {
    for _ in 0..<times {
      try await screen.playToTheNextLook()
      queue.sync {}
    }
  }

  private func stop(_ screen: PretendScreen, byLeaving: Bool) {
    if byLeaving { screen.session.leaveForeground() } else { screen.session.pause(.person) }
    queue.sync {}
  }

  /// The two bytes a save changes, in the file with this name. Nothing is read through `load`, which may move files.
  private func bytes(in name: String) throws -> [UInt8]? {
    guard let file = folder.bytes(name) else { return nil }
    let copy = Folder()
    try FileManager.default.createDirectory(at: copy.url, withIntermediateDirectories: true)
    try file.write(to: copy.url.appending(path: "save"))
    return try copy.files.load(gameSHA256: Data(count: 32)).save.map { [$0[1], $0[2]] }
  }

  private func leaveNoRoomForTheMoment() throws -> URL {
    let inTheWay = folder.url.appending(path: "moment.new")
    try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
    return inTheWay
  }

  // MARK: Whether the save is known to be whole

  @Test func halfwayThroughASaveNothingSaysItIsWhole() async throws {
    let screen = try await openMidSave()
    #expect(!screen.session.isSaveWhole)
    stop(screen, byLeaving: false)
    #expect(try bytes(in: "save") == half)
    #expect(!screen.session.isSaveWhole, "being on disk doesn't make it whole")
  }

  @Test func justAfterASaveItIsTooSoonToSayItIsWhole() async throws {
    let screen = try await openMidSave()
    try await step(.b, screen)
    #expect(!screen.session.isSaveWhole)
    try await look(screen, times: 1)
    stop(screen, byLeaving: true)
    #expect(try bytes(in: "save") == whole)
    #expect(!screen.session.isSaveWhole, "one look proves nothing")
  }

  @Test func aSaveThatHasSettledIsWhole() async throws {
    try folder.files.write(save: save(0x11, 0x11), number: 1)
    let screen = try open()
    #expect(screen.session.isSaveWhole, "the game was opened with it")
    try await screen.play(5)
    try await step(.a, screen)
    try await step(.b, screen)
    try await look(screen)
    #expect(screen.session.isSaveWhole)
    stop(screen, byLeaving: false)
    #expect(screen.session.isSaveWhole)
  }

  @Test func aPauseWithRoomForOnlyAHalfMadeSaveLeavesTheGoodOne() async throws {
    let screen = try await openMidSave()
    _ = try leaveNoRoomForTheMoment()
    stop(screen, byLeaving: false)
    #expect(try bytes(in: "save") == good)
    #expect(folder.bytes("save.before") == nil)
    try await waitUntil { screen.session.notice == .notKept }

    try await goOn(screen)
    try await step(.b, screen)
    try await look(screen)
    #expect(try bytes(in: "save") == whole, "written once the game goes on")
  }

  @Test func aPauseWithRoomForOnlyTheSaveWritesOneThatHasSettled() async throws {
    let screen = try await openMidSave()
    try await step(.b, screen)
    let inTheWay = folder.url.appending(path: "save.new")
    try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
    try await look(screen)
    #expect(try bytes(in: "save") == good, "settled, but it couldn't be written")
    try FileManager.default.removeItem(at: inTheWay)
    _ = try leaveNoRoomForTheMoment()
    stop(screen, byLeaving: false)
    #expect(try bytes(in: "save") == whole)
    #expect(folder.bytes("save.before") == nil)
    try await waitUntil { screen.session.notice == .notKept }
  }

  /// The look and the pause both see the same half of a save, which proves nothing.
  @Test func aPauseOneFrameAfterALookLeavesTheGoodSaveWhenTheMomentDoesNotFit() async throws {
    let screen = try await openMidSave()
    try await look(screen, times: 1)
    _ = try leaveNoRoomForTheMoment()
    try await screen.play()
    stop(screen, byLeaving: false)
    #expect(try bytes(in: "save") == good)
    #expect(folder.bytes("save.before") == nil)
    try await waitUntil { screen.session.notice == .notKept }
  }

  /// Only a few frames are played in a stall, however long it was.
  @Test func aStallNeverMakesAHalfMadeSaveLookWhole() async throws {
    let screen = try await openMidSave()
    try await screen.play(120)
    try await screen.stall()
    queue.sync {}
    #expect(try bytes(in: "save") == good)
    #expect(folder.bytes("save.before") == nil)
  }

  @Test(arguments: [true, false]) func stoppingOneFrameAfterALookKeepsTheGoodSaveToo(byLeaving: Bool) async throws {
    let screen = try await openMidSave()
    try await look(screen, times: 1)
    try await screen.play()
    stop(screen, byLeaving: byLeaving)
    #expect(try bytes(in: "save") == half)
    #expect(try bytes(in: "save.before") == good)

    // Again, with the good save under its second name already.
    try await goOn(screen)
    try await step(.b, screen)
    try await look(screen, times: 1)
    try await screen.play()
    stop(screen, byLeaving: byLeaving)
    #expect(try bytes(in: "save") == whole)
    #expect(try bytes(in: "save.before") == good)
    try await goOn(screen)
    try await look(screen)
    #expect(folder.names == ["moment", "save"])
  }

  @Test func leavingWithRoomForOnlyAHalfMadeSaveKeepsTheGoodOneToo() async throws {
    let screen = try await openMidSave()
    _ = try leaveNoRoomForTheMoment()
    stop(screen, byLeaving: true)
    #expect(try bytes(in: "save") == half)
    #expect(try bytes(in: "save.before") == good)
    #expect(screen.session.notice == .notKept)
  }

  @Test(arguments: [true, false])
  func aHalfMadeSaveKeepsTheGoodOneUntilTheGameHasFinishedSaving(byLeaving: Bool) async throws {
    let screen = try await openMidSave()
    stop(screen, byLeaving: byLeaving)
    #expect(folder.names == ["moment", "save", "save.before"])
    #expect(try bytes(in: "save") == half)
    #expect(try bytes(in: "save.before") == good)

    try await goOn(screen)
    try await step(.b, screen)
    try await look(screen)
    #expect(try bytes(in: "save") == whole)
    #expect(folder.names == ["moment", "save"])
  }

  /// Saving and then leaving at once is what most people do.
  @Test func aWholeSaveStoppedTooSoonToTellIsTheOneKeptNextTime() async throws {
    let screen = try await openMidSave()
    try await step(.b, screen)
    stop(screen, byLeaving: true)
    #expect(try bytes(in: "save.before") == good)

    let next = try open()
    try await next.play()
    try await look(next)
    #expect(folder.names == ["moment", "save"], "it stayed the same while the game went on")
    try await step(.a, next)
    stop(next, byLeaving: true)
    #expect(try bytes(in: "save") == [0x33, 0x22])
    #expect(try bytes(in: "save.before") == whole)
  }

  @Test(arguments: [true, false]) func twoSavesTooSoonToTellKeepTheGoodOne(restarting: Bool) async throws {
    var screen = try await openMidSave()
    stop(screen, byLeaving: true)
    if restarting { screen = try open() }
    try await goOn(screen)
    try await step(.b, screen)
    stop(screen, byLeaving: false)
    #expect(try bytes(in: "save") == whole)
    #expect(try bytes(in: "save.before") == good)
  }

  @Test func aSaveThatNeverSettlesKeepsTheLastOneThatDid() async throws {
    try folder.files.write(save: save(0x11, 0x11), number: 1)
    let screen = try open(neverSettles)
    try await screen.play()
    for _ in 0..<2 {
      let before = folder.bytes("save")
      try await look(screen, times: 5)
      let isWritten = folder.bytes("save") != before
      #expect(isWritten)
      #expect(try bytes(in: "save.before") == good)
    }
  }

  /// The game started again from a half-made save. That the save then stays the same doesn't make it whole.
  @Test func anotherVersionOfTheGameNeverCostsTheGoodSave() async throws {
    let screen = try await openMidSave()
    stop(screen, byLeaving: true)
    for _ in 0..<2 {
      let other = try open(otherVersion)
      try await other.play()
      try await look(other, times: 6)
      stop(other, byLeaving: false)
      stop(other, byLeaving: true)
      #expect(try bytes(in: "save") == half)
      #expect(try bytes(in: "save.before") == good)
    }
  }

  @Test func withoutASecondNameForTheGoodSaveOnlyLeavingReplacesIt() async throws {
    let screen = try await openMidSave()
    // A file on another disk can't be given a second name here.
    let place = folder.url.appending(path: "save")
    try FileManager.default.removeItem(at: place)
    try FileManager.default.createSymbolicLink(atPath: place.path, withDestinationPath: "/dev/null")
    func isReplaced() -> Bool { (try? FileManager.default.destinationOfSymbolicLink(atPath: place.path)) == nil }
    stop(screen, byLeaving: false)
    #expect(!isReplaced())
    try await waitUntil { screen.session.notice == .notKept }
    stop(screen, byLeaving: true)
    #expect(isReplaced())
    #expect(try bytes(in: "save") == half)
    #expect(screen.session.notice == nil)
  }

  @Test func withoutASecondNameForTheGoodSaveTheFifthLookLeavesIt() async throws {
    try folder.files.write(save: save(0x11, 0x11), number: 1)
    let screen = try open(neverSettles)
    let place = folder.url.appending(path: "save")
    try FileManager.default.removeItem(at: place)
    try FileManager.default.createSymbolicLink(atPath: place.path, withDestinationPath: "/dev/null")
    try await screen.play()
    try await look(screen, times: 6)
    #expect(try FileManager.default.destinationOfSymbolicLink(atPath: place.path) == "/dev/null")
    #expect(folder.names == ["save"])
    try await waitUntil { screen.session.notice == .notKept }
  }

  /// Where the app can be killed while it keeps a half-made save.
  enum KilledAfter: CaseIterable { case moment, secondName, save }

  private func writeAsIfKilled(after step: KilledAfter) throws {
    try folder.files.write(save: save(0x11, 0x11), number: 1)
    let core = try GameCore(game: twoStepSaver)
    try core.install(save: save(0x11, 0x11))
    for _ in 0..<5 { core.run(keys: []) }
    for _ in 0..<5 { core.run(keys: .a) }
    let moment = Moment(
      gameSHA256: Data(SHA256.hash(data: twoStepSaver)), mgbaCommit: GameCore.emulatorCommit,
      stateVersion: GameCore.stateVersion, save: try #require(core.save), state: try core.saveState())
    try #require(moment.save[1] == 0x22 && moment.save[2] == 0x11)
    try folder.files.write(moment: moment, number: 2)
    if step == .moment { return }
    try FileManager.default.linkItem(
      at: folder.url.appending(path: "save"), to: folder.url.appending(path: "save.before"))
    if step == .save { try folder.files.write(save: moment.save, number: 2) }
  }

  @Test(arguments: KilledAfter.allCases)
  func aKillWhileKeepingAHalfMadeSaveNeverCostsTheGoodOne(after step: KilledAfter) async throws {
    try writeAsIfKilled(after: step)
    let screen = try open()
    #expect(screen.session.notice == nil)
    try await screen.play()
    stop(screen, byLeaving: false)
    #expect(try bytes(in: "save") == half)
    #expect(try bytes(in: "save.before") == good)

    try await goOn(screen)
    try await self.step(.b, screen)
    try await look(screen)
    #expect(try bytes(in: "save") == whole)
    #expect(folder.names == ["moment", "save"])
  }

  @Test(arguments: KilledAfter.allCases)
  func aKillAndThenAnotherVersionNeverCostTheGoodSave(after step: KilledAfter) throws {
    try writeAsIfKilled(after: step)
    let kept = try folder.files.load(gameSHA256: Data(count: 32))
    #expect(kept.save?[1] == 0x22, "the newest is used")
    #expect(try bytes(in: "save") == half)
    #expect(try bytes(in: "save.before") == good)
    #expect(folder.names == ["moment.other-1", "save", "save.before"])
  }

  /// Killed after a whole save was written and before the older one was let go.
  @Test func anOlderSaveLeftBehindGoesWithTheNextWholeOne() async throws {
    try folder.files.write(save: save(0x11, 0x11), number: 1)
    let before = folder.url.appending(path: "save.before")
    try FileManager.default.linkItem(at: folder.url.appending(path: "save"), to: before)
    try folder.files.write(save: save(0x22, 0x22), number: 2)
    let screen = try open()
    try await screen.play()
    try await look(screen)
    #expect(try bytes(in: "save.before") == good, "nothing new was saved")
    try await step(.a, screen)
    try await step(.b, screen)
    try await step(.a, screen)
    try await look(screen)
    #expect(folder.names == ["save"])
  }

  @Test func aGoodSaveKeptAlreadyNeverStopsTheNextWrite() async throws {
    let screen = try await openMidSave()
    let inTheWay = folder.url.appending(path: "save.new")
    try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
    stop(screen, byLeaving: false)
    #expect(try bytes(in: "save") == good)
    try FileManager.default.removeItem(at: inTheWay)
    try await goOn(screen)
    stop(screen, byLeaving: false)
    #expect(try bytes(in: "save") == half)
    #expect(try bytes(in: "save.before") == good)
  }

  @Test func aFullPhoneNeverCostsTheGoodSaveBeforeTheNextOneIsKept() async throws {
    let screen = try await openMidSave()
    stop(screen, byLeaving: false)
    try await goOn(screen)
    try await step(.b, screen)
    let inTheWay = folder.url.appending(path: "save.new")
    try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
    try await look(screen)
    #expect(try bytes(in: "save") == half, "the whole one couldn't be written")
    #expect(try bytes(in: "save.before") == good)

    try FileManager.default.removeItem(at: inTheWay)
    try await look(screen)
    #expect(try bytes(in: "save") == whole)
    #expect(folder.bytes("save.before") == nil)
  }

  /// The app was killed after the second pause wrote its moment, and then the game was updated.
  @Test func aMomentThatFailedNeverMakesTheNextSaveLookOlder() async throws {
    try folder.files.write(save: save(0x11, 0x11), number: 1)
    let screen = try open()
    try await screen.play(5)
    let inTheWay = try leaveNoRoomForTheMoment()
    stop(screen, byLeaving: false)
    try FileManager.default.removeItem(at: inTheWay)
    try await goOn(screen)
    try await step(.a, screen)
    let noSave = folder.url.appending(path: "save.new")
    try FileManager.default.createDirectory(at: noSave, withIntermediateDirectories: true)
    stop(screen, byLeaving: false)
    try FileManager.default.removeItem(at: noSave)
    #expect(try bytes(in: "save") == good)
    #expect(try folder.files.load(gameSHA256: Data(count: 32)).save?[1] == 0x22, "the newest is used")
  }

  @Test func aRescuedSaveIsNotWrittenBesideANewMoment() async throws {
    try writeAsIfKilled(after: .moment)
    let screen = try open(otherVersion)
    let rescued = folder.bytes("save")
    try await screen.play()
    stop(screen, byLeaving: false)
    #expect(folder.bytes("save") == rescued)
  }

  @Test func theOlderSaveIsNeverUsedByItself() throws {
    try folder.files.write(save: save(0x11, 0x11), number: 7)
    let place = folder.url.appending(path: "save"), before = folder.url.appending(path: "save.before")
    try FileManager.default.moveItem(at: place, to: before)
    let kept = try folder.files.load(gameSHA256: Data(count: 32))
    #expect(kept.save == nil && kept.moment == nil)
    #expect(folder.names == ["save.before"])
  }

  @Test(.enabled("the screen is locked, or this disk has no file protection") { try passesOnProtection() })
  func theOlderSaveIsProtectedAndLeftOutOfBackupsLikeTheOthers() async throws {
    try makeProtected(folder.url)
    let screen = try await openMidSave()
    stop(screen, byLeaving: true)
    let before = folder.url.appending(path: "save.before")
    #expect(try protection(before) == .completeUntilFirstUserAuthentication)
    let place = URL(fileURLWithPath: folder.url.path)
    #expect(try place.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup == true)
  }
}
