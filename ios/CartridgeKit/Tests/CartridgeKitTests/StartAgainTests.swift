@testable import CartridgeKit
import CryptoKit
import Dispatch
import Foundation
import Testing

/// Writes 0x22 to its save while A is held, and 0x21 back while B is.
private let goesBack = Data(
  madeUpGame([
    0xE3A0_040E, 0xE5D0_1000, 0xE3A0_4301, 0xE284_4E13, 0xE3A0_2022, 0xE3A0_3021, 0xE1D4_50B0, 0xE315_0001,
    0x05C0_2001, 0xE315_0002, 0x05C0_3001, 0xEAFF_FFF9,
  ]))

/// Starting the game again from its save: the old session is left, and another opens on the same files.
@MainActor @Suite struct StartAgainTests {
  private let folder = Folder()
  private let queue = DispatchQueue(label: "Saves in a test")
  private let game = Data(batteryGame)
  private let old = Data(repeating: 0x21, count: 32 * 1024)

  private func open(
    _ game: Data? = nil, startsAgain: Bool = false, undismissed: [GameSession.Notice] = [],
    wasSaveWhole: Bool = true
  ) throws -> PretendScreen {
    let screen = PretendScreen(
      try GameSession(
        game: game ?? self.game, files: folder.files, startsAgain: startsAgain, undismissed: undismissed,
        wasSaveWhole: wasSaveWhole, savesOn: queue))
    screen.session.resume()
    return screen
  }

  private func kept(_ game: Data? = nil) throws -> SaveFiles.Loaded {
    try folder.files.load(gameSHA256: Data(SHA256.hash(data: game ?? self.game)))
  }

  /// Leaves a game that read 0x21 as it started, and has just saved 0x5A. It is too soon to tell if that save is whole.
  private func leaveAGameThatSaved() async throws -> PretendScreen {
    try folder.files.write(save: old, number: 1)
    let screen = try open()
    try await screen.play(20)
    screen.session.input.touch(.a, at: screen.time)
    try await screen.play(10)
    #expect(hasRead(0x21, screen))
    #expect(screen.session.leaveForeground(), "both are on disk")
    return screen
  }

  @Test func itStartsFromTheNewestSaveAndNotFromTheMoment() async throws {
    _ = try await leaveAGameThatSaved()
    let again = try open(startsAgain: true)
    #expect(again.session.window == nil, "it isn't where the game was left")
    #expect(again.session.notice == nil)
    try await again.play(20)
    #expect(hasRead(0x5A, again), "only a game that starts reads its save")
  }

  @Test func theMomentStaysUntilTheNewGameIsKept() async throws {
    _ = try await leaveAGameThatSaved()
    let before = folder.bytes("moment"), number = try kept().number
    let again = try open(startsAgain: true)
    try await again.play(20)
    #expect(folder.names == ["moment", "save", "save.before"], "nothing was set aside")
    let isUntouched = before != nil && folder.bytes("moment") == before
    #expect(isUntouched)

    again.session.pause(.person)
    queue.sync {}
    let after = try kept()
    #expect(after.number > number)
    #expect(after.moment != nil && after.save?.first == 0x5A)
    let isNew = folder.bytes("moment") != before
    #expect(isNew)
  }

  /// Killed before anything new was written, the app opens the game where it was left.
  @Test func aKillRightAfterItCostsNothing() async throws {
    let first = try await leaveAGameThatSaved()
    _ = try open(startsAgain: true)
    let next = try open()
    #expect(next.colour == first.colour && hasRead(0x21, next), "the moment, not a new start")
    #expect(next.session.notice == nil)
  }

  @Test func aSaveMadeAfterItBeatsTheMomentFromBefore() async throws {
    let game = Data(pokeGame(atBoot: [Poke(1, 0x11)], onA: [Poke(1, 0x22)]))
    let first = try open(game)
    try await first.play(10)
    #expect(first.session.leaveForeground())
    let again = try open(game, startsAgain: true)
    try await again.play(10)
    again.session.input.touch(.a, at: again.time)
    try await again.play(5)
    for _ in 0..<2 {
      try await again.playToTheNextLook()
      queue.sync {}
    }
    let after = try kept(game)
    #expect(after.save?[1] == 0x22 && after.moment == nil)
  }

  @Test func aGameWithoutASaveStartsFromItsBeginning() async throws {
    let game = Data(homebrew)
    let first = try open(game)
    first.session.input.touch(.a, at: 0)
    try await first.play(20)
    #expect(!first.session.hasSave && first.session.isSaveWhole, "there is nothing to lose")
    #expect(first.session.leaveForeground())
    let again = try open(game, startsAgain: true)
    #expect(again.colour != first.colour)
    try await again.play(20)
    #expect(again.colour == [255, 0, 0])
    #expect(folder.names == ["moment"] && again.session.notice == nil)
  }

  @Test func anEmptySaveChipIsNoSave() async throws {
    let clock = Data(repeating: 0x07, count: 16)
    for (save, isOne) in [(Data(repeating: 0xFF, count: 128 * 1024), false), (Data([0]) + old.dropFirst(), true)] {
      try folder.files.write(save: save + clock, number: 1)
      #expect(try open().session.hasSave == isOne)
    }
  }

  /// The good save before a half-made one stays until the new game has saved.
  @Test func startingFromAHalfMadeSaveKeepsTheGoodOne() async throws {
    let game = Data(pokeGame(atBoot: [], onA: [Poke(1, 0x22)]))
    try folder.files.write(save: old, number: 1)
    let good = folder.bytes("save")
    let first = try open(game)
    try await first.play(10)
    first.session.input.touch(.a, at: first.time)
    try await first.play(5)
    #expect(first.session.leaveForeground())
    #expect(folder.names == ["moment", "save", "save.before"])

    let again = try open(game, startsAgain: true)
    try await again.play()
    for _ in 0..<6 {
      try await again.playToTheNextLook()
      queue.sync {}
    }
    #expect(again.session.leaveForeground())
    let isStillThere = good != nil && folder.bytes("save.before") == good
    #expect(isStillThere, "staying the same doesn't make it whole")
    #expect(!again.session.isSaveWhole)
  }

  /// No good save stands beside a half-made first one to give it away.
  @Test func aHalfMadeFirstSaveIsNotCalledWholeUntilTheGameSavesAgain() async throws {
    let game = Data(pokeGame(atBoot: [Poke(1, 0x11)], onA: [Poke(1, 0x22)]))
    let first = try open(game)
    try await first.play(10)
    #expect(first.session.leaveForeground())
    #expect(folder.names == ["moment", "save"] && !first.session.isSaveWhole)

    let again = try open(game, startsAgain: true, wasSaveWhole: first.session.isSaveWhole)
    try await again.play()
    try await playOnForTwoLooks(again)
    #expect(!again.session.isSaveWhole, "staying the same doesn't make it whole")
    again.session.input.touch(.a, at: again.time)
    try await again.play(5)
    try await playOnForTwoLooks(again)
    #expect(again.session.isSaveWhole)
  }

  /// The new save may be half-made too, so neither can be trusted alone.
  @Test func leavingASecondUnfinishedSaveKeepsTheDoubtfulFirst() async throws {
    let game = Data(pokeGame(atBoot: [], onA: [Poke(1, 0x22)]))
    try folder.files.write(save: old, number: 1)
    let doubtful = folder.bytes("save")
    try await saveAndLeaveAtOnce(game, try open(game, startsAgain: true, wasSaveWhole: false))
    let isKept = doubtful != nil && folder.bytes("save.before") == doubtful
    #expect(isKept)

    let next = try open(game)
    #expect(!next.session.isSaveWhole)
    try await next.play()
    try await playOnForTwoLooks(next)
    #expect(next.session.isSaveWhole && folder.names == ["moment", "save"], "it has settled")
  }

  @Test func theFirstGoodSaveStaysTheOneKeptWhenDoubtWasOnDisk() async throws {
    let game = Data(pokeGame(atBoot: [], onA: [Poke(1, 0x22)]))
    try folder.files.write(save: old, number: 1)
    let good = folder.bytes("save")
    try folder.files.keepSaveBefore()
    try folder.files.write(save: Data(repeating: 0x33, count: old.count), number: 2)
    try await saveAndLeaveAtOnce(game, try open(game, startsAgain: true))
    let isKept = good != nil && folder.bytes("save.before") == good
    #expect(isKept)
  }

  @Test func aSaveThatGoesBackToADoubtfulOneIsKeptAlready() async throws {
    try folder.files.write(save: old, number: 1)
    let screen = try open(goesBack, startsAgain: true, wasSaveWhole: false)
    try await screen.play(10)
    // A file on another disk can't be given a second name here.
    let save = folder.url.appending(path: "save"), aside = folder.url.appending(path: "aside")
    try FileManager.default.moveItem(at: save, to: aside)
    try FileManager.default.createSymbolicLink(atPath: save.path, withDestinationPath: "/dev/null")
    screen.session.input.touch(.a, at: screen.time)
    try await screen.play(5)
    screen.session.pause(.person)
    try await waitUntil { screen.session.notice == .notKept }
    #expect(try FileManager.default.destinationOfSymbolicLink(atPath: save.path) == "/dev/null", "only leaving replaces it")

    try FileManager.default.removeItem(at: save)
    try FileManager.default.moveItem(at: aside, to: save)
    screen.session.resume()
    screen.session.input.touch([], at: screen.time)
    try await screen.play()
    screen.session.input.touch(.b, at: screen.time)
    try await screen.play(5)
    #expect(screen.session.leaveForeground(), "so the game can start again")
    #expect(screen.session.notice == nil)
    #expect(try kept(goesBack).save?[1] == 0x21 && folder.names == ["moment", "save"], "it was on disk already")
  }

  private func saveAndLeaveAtOnce(_ game: Data, _ screen: PretendScreen) async throws {
    try await screen.play(10)
    screen.session.input.touch(.a, at: screen.time)
    try await screen.play(5)
    #expect(screen.session.leaveForeground())
    #expect(try kept(game).save?[1] == 0x22)
  }

  @Test func anEmptyChipHasNothingToLoseAfterStartingAgain() async throws {
    let first = try open()
    try await first.play(10)
    #expect(first.session.leaveForeground())
    #expect(!first.session.hasSave && !first.session.isSaveWhole, "nobody has looked at it yet")
    let again = try open(startsAgain: true, wasSaveWhole: first.session.isSaveWhole)
    try await again.play(10)
    #expect(again.session.isSaveWhole)
  }

  private func playOnForTwoLooks(_ screen: PretendScreen) async throws {
    for _ in 0..<2 {
      try await screen.playToTheNextLook()
      queue.sync {}
    }
  }

  /// When only the moment has the newest save, that is on disk by itself before the game runs.
  @Test func aSaveOnlyTheMomentHasIsWrittenFirst() async throws {
    _ = try await leaveAGameThatSaved()
    let moment = folder.bytes("moment")
    try folder.files.write(save: old, number: 1)
    let good = folder.bytes("save")
    let again = try open(startsAgain: true)
    #expect(folder.names == ["moment", "save", "save.before"])
    let areUntouched = folder.bytes("moment") == moment && folder.bytes("save.before") == good
    #expect(areUntouched)
    let copy = Folder()
    try FileManager.default.createDirectory(at: copy.url, withIntermediateDirectories: true)
    try #require(folder.bytes("save")).write(to: copy.url.appending(path: "save"))
    #expect(try copy.files.load(gameSHA256: Data(count: 32)).save?.first == 0x5A)
    try await again.play(20)
    #expect(hasRead(0x5A, again))
  }

  @Test(arguments: ["moment.new", "save.new"])
  func leavingSaysWhenItCouldNotKeepEverything(inTheWay: String) async throws {
    try folder.files.write(save: old, number: 1)
    let screen = try open()
    screen.session.input.touch(.a, at: 0)
    try await screen.play(10)
    let place = folder.url.appending(path: inTheWay)
    try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
    #expect(!screen.session.leaveForeground(), "so the game must not start again")
    #expect(screen.session.notice == .notKept)
    try FileManager.default.removeItem(at: place)
    #expect(screen.session.leaveForeground())
  }

  @Test func afterAnOpeningThatFailedItCanBeTriedAgain() async throws {
    _ = try await leaveAGameThatSaved()
    let save = folder.url.appending(path: "save"), names = folder.names, moment = folder.bytes("moment")
    try FileManager.default.setAttributes([.posixPermissions: 0], ofItemAtPath: save.path)
    #expect(throws: SaveFiles.Failure.system(EACCES)) { try open(startsAgain: true) }
    try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: save.path)
    let isUntouched = folder.names == names && folder.bytes("moment") == moment
    #expect(isUntouched)
    let again = try open(startsAgain: true)
    try await again.play(20)
    #expect(hasRead(0x5A, again))
  }

  @Test func newsNobodyDismissedIsStillThere() async throws {
    _ = try await leaveAGameThatSaved()
    try folder.damage("save")
    try folder.damage("moment")
    let first = try open()
    #expect(first.session.notices == [.saveSetAside, .momentSetAside])
    #expect(first.session.leaveForeground())
    let second = try open(startsAgain: true, undismissed: first.session.notices)
    #expect(second.session.notices == [.saveSetAside, .momentSetAside], "the most serious first")
    second.session.dismiss(.saveSetAside)
    second.session.input.touch(.a, at: second.time)
    try await second.play(20)
    #expect(second.session.leaveForeground())
    try folder.damage("save")
    let third = try open(startsAgain: true, undismissed: second.session.notices)
    #expect(third.session.notices == [.saveSetAside, .momentSetAside], "older news never hides a new loss")
    #expect(third.session.leaveForeground())
    third.session.dismiss(.saveSetAside)
    third.session.dismiss(.momentSetAside)
    #expect(try open(startsAgain: true, undismissed: third.session.notices).session.notices.isEmpty)
  }

  @Test func tenTimesLeaveNothingBehindAndTheNumbersRise() async throws {
    struct Weak { weak var sound: SoundRing? }
    var earlier: [Weak] = []
    var screen = try await leaveAGameThatSaved()
    var number = try kept().number
    for _ in 0..<10 {
      earlier.append(Weak(sound: screen.session.sound))
      #expect(screen.session.leaveForeground())
      screen = try open(startsAgain: true)
      try await screen.play(20)
      #expect(hasRead(0x5A, screen))
      #expect(screen.session.leaveForeground())
      let next = try kept().number
      #expect(next > number)
      number = next
    }
    // A session's thread keeps its loop, and the loop keeps its sound.
    try await waitUntil { earlier.allSatisfy { $0.sound == nil } }
    #expect(folder.names == ["moment", "save", "save.before"])
  }
}
