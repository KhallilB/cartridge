import CartridgeKit
import CryptoKit
import Foundation
import Synchronization
import Testing

/// Counts frames in its background colour: wait for line 160, add one, wait for the line to pass.
private let counter = Data(
  madeUpGame([
    0xE3A0_0301, 0xE3A0_1000, 0xE1C0_10B0, 0xE3A0_4405, 0xE3A0_5000, 0xE1D0_30B6, 0xE353_00A0, 0x1AFF_FFFC,
    0xE285_5001, 0xE1C4_50B0, 0xE1D0_30B6, 0xE353_00A0, 0x0AFF_FFFC, 0xEAFF_FFF6,
  ]))

/// Drives a session as a 60 Hz screen would, waiting for each frame.
@MainActor private final class PretendScreen {
  let session: GameSession
  private var refreshes = 0
  var time: Double { Double(refreshes) / 60 }

  init(_ session: GameSession) { self.session = session }

  func play(_ count: Int = 1) async throws {
    for _ in 0..<count {
      let before = session.framesPlayed
      refreshes += 1
      session.screenRefreshed(at: time, interval: 1 / 60)
      try await waitUntil { session.framesPlayed > before }
    }
  }

  /// A refresh that should play nothing. A second one can't overtake the first, so nothing is left running.
  func refreshPaused() async throws {
    let before = session.framesPlayed
    for _ in 0..<20 {
      refreshes += 1
      session.screenRefreshed(at: time, interval: 1 / 60)
      try await Task.sleep(for: .milliseconds(1))
    }
    #expect(session.framesPlayed == before)
  }

  var colour: [UInt8] {
    var colour: [UInt8] = []
    session.withNewestPicture { colour = Array($0.prefix(3)) }
    return colour
  }
}

@MainActor private func waitUntil(_ isDone: () -> Bool) async throws {
  // Only a broken loop gets anywhere near this.
  for _ in 0..<20_000 where !isDone() { try await Task.sleep(for: .milliseconds(1)) }
  try #require(isDone())
}

@MainActor private func soundWaiting(in session: GameSession) -> [Int16] {
  var samples = [Int16](repeating: 0, count: session.sound.capacity * 2)
  let pairs = samples.withUnsafeMutableBufferPointer { session.sound.read(into: $0) }
  return Array(samples.prefix(pairs * 2))
}

/// Whether `batteryGame` read a save starting with `byte` when it started: five bits of red, then green.
@MainActor private func hasRead(_ byte: UInt8, _ screen: PretendScreen) -> Bool {
  screen.colour[0] >> 3 == byte & 31 && screen.colour[1] >> 3 == byte >> 5
}

/// The seconds on the play-test game's clock: a row of blocks, 4 pixels apart.
@MainActor private func secondsShown(_ screen: PretendScreen) -> Int {
  var seconds = 0
  screen.session.withNewestPicture { picture in
    seconds = stride(from: 150 * 240 * 4, to: 151 * 240 * 4, by: 16).count { picture[$0] != 0 || picture[$0 + 1] != 0 }
  }
  return seconds
}

@MainActor @Suite struct GameSessionTests {
  private let folder = Folder()

  private func open(_ game: Data) throws -> PretendScreen { PretendScreen(try GameSession(game: game, files: folder.files)) }

  @Test func theGameSeesTheKeysAndTheScreenSeesTheGame() async throws {
    let screen = try open(Data(homebrew))
    screen.session.resume()
    try await screen.play(20)
    #expect(screen.colour == [255, 0, 0])
    screen.session.input.touch(.a, at: screen.time)
    try await screen.play(10)
    #expect(screen.colour == [0, 255, 0])
  }

  @Test func nothingRunsUntilResumedOrOncePaused() async throws {
    let screen = try open(counter)
    try await screen.refreshPaused()
    screen.session.resume()
    try await screen.play(3)
    screen.session.pause(.person)
    #expect(screen.session.state == .paused(.person))
    try await screen.refreshPaused()
  }

  @Test func aLongPauseIsNotPlayedBackFast() async throws {
    let screen = try open(counter)
    screen.session.resume()
    try await screen.play(3)
    screen.session.pause(.person)
    try await screen.refreshPaused()
    screen.session.resume()
    let before = screen.session.framesPlayed
    try await screen.play()
    #expect(screen.session.framesPlayed == before + 1)
  }

  @Test func leavingKeepsBothFilesAndComingBackGoesOn() async throws {
    let game = Data(batteryGame)
    let first = try open(game)
    first.session.resume()
    first.session.input.touch(.a, at: 0)
    try await first.play(30)
    first.session.leaveForeground()
    #expect(folder.names == ["moment", "save"])
    #expect(first.session.state == .paused(.leftApp))
    #expect(first.session.input.keys(at: first.time).isEmpty)
    #expect(first.session.notice == nil)

    let kept = try folder.files.load(gameSHA256: Data(SHA256.hash(data: game)))
    #expect(kept.save?.first == 0x5A)
    #expect(kept.moment?.save == kept.save)
  }

  @Test func comingBackShowsAndPlaysTheNextFrame() async throws {
    let first = try open(counter)
    first.session.resume()
    try await first.play(40)
    first.session.leaveForeground()
    let second = try open(counter)
    let waiting = second.colour
    #expect(waiting != first.colour, "the frame after the last one shown")
    first.session.resume()
    second.session.resume()
    try await first.play()
    #expect(first.colour == waiting)
    try await second.play()
    #expect(second.colour == waiting, "that frame wasn't used up by showing it")
    try await first.play(5)
    try await second.play(5)
    #expect(second.colour == first.colour)
  }

  /// A game's clock can be set. How far it is from the phone's is in the save's last 16 bytes.
  @Test func theGamesOwnClockIsRightAfterComingBack() async throws {
    let start: Int64 = 1_767_225_600  // on the minute
    let game = Data(try playTestGame())
    // The clock said 40 seconds past when the phone said none.
    let shown = Calendar(identifier: .gregorian).dateComponents(
      [.year, .month, .day, .hour, .minute, .second], from: Date(timeIntervalSince1970: Double(start + 40)))
    let parts = [shown.year! - 2000, shown.month!, shown.day!, 0, shown.hour!, shown.minute!, shown.second!]
    let digits = parts.map { UInt8($0 / 10 * 16 + $0 % 10) }
    let tail = Data(digits) + [0x40] + withUnsafeBytes(of: start.littleEndian) { Data($0) }
    try folder.files.write(save: Data(repeating: 0xFF, count: 128 * 1024) + tail, number: 1)

    let first = PretendScreen(try GameSession(game: game, files: folder.files, clock: start))
    first.session.resume()
    try await first.play(10)
    try #require(secondsShown(first) == 40)
    first.session.leaveForeground()

    let second = PretendScreen(try GameSession(game: game, files: folder.files, clock: start))
    second.session.resume()
    try await second.play(10)
    #expect(secondsShown(second) == 40)
    #expect(second.session.notice == nil)
  }

  @Test func aDamagedMomentIsSetAsideAndTheSaveStillCounts() async throws {
    let first = try open(Data(batteryGame))
    first.session.resume()
    first.session.input.touch(.a, at: 0)
    try await first.play(30)
    first.session.leaveForeground()
    let damaged = try folder.damage("moment")

    let second = try open(Data(batteryGame))
    #expect(second.session.notice == .momentSetAside)
    #expect(folder.bytes("moment.damaged-1") == damaged, "kept exactly as it was")
    second.session.resume()
    try await second.play(20)
    #expect(hasRead(0x5A, second))
    second.session.dismissNotice()
    #expect(second.session.notice == nil)
  }

  @Test func aDamagedSaveIsSetAsideAndTheMomentStillCounts() async throws {
    let first = try open(Data(batteryGame))
    first.session.resume()
    first.session.input.touch(.a, at: 0)
    try await first.play(30)
    first.session.leaveForeground()
    let damaged = try folder.damage("save")

    let second = try open(Data(batteryGame))
    #expect(second.session.notice == .saveSetAside)
    #expect(folder.bytes("save.damaged-1") == damaged)
    second.session.leaveForeground()
    let kept = try folder.files.load(gameSHA256: Data(SHA256.hash(data: Data(batteryGame))))
    #expect(kept.save?.first == 0x5A, "the moment had it too")
  }

  @Test func anotherGamesMomentIsNotPlayed() async throws {
    let other = try open(Data(homebrew))
    other.session.resume()
    try await other.play(20)
    other.session.leaveForeground()
    let screen = try open(counter)
    #expect(screen.session.notice == nil)
    #expect(screen.colour != [255, 0, 0])
    screen.session.resume()
    try await screen.play(10)
    #expect(screen.colour != [255, 0, 0])
  }

  @Test func aMomentWithoutASaveNeverBlanksOne() async throws {
    let game = Data(batteryGame)
    let core = try GameCore(game: game)
    let moment = Moment(
      gameSHA256: Data(SHA256.hash(data: game)), mgbaCommit: GameCore.emulatorCommit,
      stateVersion: GameCore.stateVersion, save: Data(), state: try core.saveState())
    try folder.files.write(save: Data(repeating: 0x21, count: 32 * 1024), number: 1)
    try folder.files.write(moment: moment, number: 2)
    let screen = try open(game)
    screen.session.resume()
    try await screen.play(20)
    #expect(hasRead(0x21, screen))
  }

  @Test func aSaveThatCantBeWrittenIsSaid() async throws {
    let session = try GameSession(game: counter, files: folder.files)
    try Data().write(to: folder.url)  // a file where the folder should go
    session.leaveForeground()
    #expect(session.notice == .notKept)
  }

  /// The files are as the app leaves them when it dies right after the save, with no moment to go with it.
  @Test func anOldMomentNeverBringsBackAnOlderSave() async throws {
    try folder.files.write(save: Data(repeating: 0x21, count: 32 * 1024), number: 1)
    let first = try open(Data(batteryGame))
    first.session.resume()
    try await first.play(20)
    first.session.leaveForeground()
    let oldMoment = folder.bytes("moment")

    first.session.resume()
    first.session.input.touch(.a, at: first.time)
    try await first.play(30)
    // In the way of the new moment, and not of the save.
    try FileManager.default.createDirectory(
      at: folder.url.appending(path: "moment.new"), withIntermediateDirectories: true)
    first.session.leaveForeground()
    #expect(first.session.notice == .notKept)
    let isStillThere = oldMoment != nil && folder.bytes("moment") == oldMoment
    #expect(isStillThere)

    let second = try open(Data(batteryGame))
    second.session.resume()
    try await second.play(20)
    #expect(hasRead(0x5A, second))
  }

  /// A moment whose checksum is good and whose state isn't one.
  private func writeRefusedMoment(save: Data, number: UInt64) throws {
    let moment = Moment(
      gameSHA256: Data(SHA256.hash(data: Data(batteryGame))), mgbaCommit: GameCore.emulatorCommit,
      stateVersion: GameCore.stateVersion, save: save, state: Data([1, 2, 3]))
    try folder.files.write(moment: moment, number: number)
  }

  @Test(arguments: SaveIs.allCases) func aRefusedMomentsSaveIsOnDiskAtOnce(save: SaveIs) async throws {
    if save != .missing { try folder.files.write(save: Data(repeating: 0x21, count: 32 * 1024), number: 1) }
    if save == .damaged { try folder.damage("save") }
    try writeRefusedMoment(save: Data(repeating: 0x5A, count: 32 * 1024), number: 2)
    let refused = folder.bytes("moment")

    let screen = try open(Data(batteryGame))
    #expect(!folder.names.contains("moment"))
    let isKept = refused != nil && folder.bytes("moment.damaged-1") == refused
    #expect(isKept)
    let kept = try folder.files.load(gameSHA256: Data(count: 32))
    #expect(kept.save?.first == 0x5A && kept.number == 2, "without playing or leaving first")
    screen.session.resume()
    try await screen.play(20)
    #expect(hasRead(0x5A, screen))
  }

  @Test func aRefusedMomentWithoutASaveStartsTheGameAfresh() async throws {
    try writeRefusedMoment(save: Data(), number: 1)
    let screen = try open(Data(batteryGame))
    #expect(screen.session.notice == .momentSetAside)
    #expect(folder.names == ["moment.damaged-1"])
    screen.session.resume()
    try await screen.play(20)
    #expect(hasRead(0xFF, screen))
  }

  @Test(arguments: [true, false]) func aDamagedSaveIsToldBeforeAMomentThatIsNoGoodEither(isRefused: Bool) throws {
    try folder.files.write(save: Data([1, 2, 3]), number: 1)
    try folder.damage("save")
    try writeRefusedMoment(save: Data(), number: 1)
    if !isRefused { try folder.damage("moment") }
    let session = try open(Data(batteryGame)).session
    #expect(session.notice == .saveSetAside)
    session.dismissNotice()
    #expect(session.notice == .momentSetAside)
    session.dismissNotice()
    #expect(session.notice == nil)
  }

  @Test func aDamagedSaveIsStillNewsAfterAnOpeningThatFailed() throws {
    try folder.files.write(save: Data([1, 2, 3]), number: 1)
    try folder.damage("save")
    let moment = folder.url.appending(path: "moment")
    try writeRefusedMoment(save: Data(), number: 1)
    try FileManager.default.setAttributes([.posixPermissions: 0], ofItemAtPath: moment.path)
    #expect(throws: SaveFiles.Failure.system(EACCES)) { try open(Data(batteryGame)) }
    try FileManager.default.removeItem(at: moment)
    #expect(throws: GameCoreError.notAGame) { try open(Data([1, 2, 3])) }
    #expect(try open(Data(batteryGame)).session.notice == .saveSetAside)
  }

  @Test func aKeyPressedWhilePausedDoesNothingOnceTheGameGoesOn() throws {
    let session = try GameSession(game: counter, files: folder.files)
    session.input.touch(.a, at: 1)
    session.resume()
    #expect(session.input.keys(at: 1).isEmpty)
    session.pause(.person)
    session.input.touch([], at: 2)
    session.input.touch(.b, at: 3)
    session.leaveForeground()
    #expect(session.input.keys(at: 3).isEmpty, "and leaving lets go of it")
  }

  @Test func aControllerLeavingPausesAndTheFirstReasonStays() throws {
    let session = try GameSession(game: counter, files: folder.files)
    session.resume()
    #expect(session.state == .playing)
    session.pause(.controllerLeft)
    session.leaveForeground()
    #expect(session.state == .paused(.controllerLeft))
  }

  @Test func theTrayButtonPausesAndNeedsANewPress() throws {
    let session = try GameSession(game: counter, files: folder.files)
    session.resume()
    session.input.pad(PadState(pressed: [.l2, .east]), map: .nintendo)
    #expect(session.state == .paused(.tray))
    session.resume()
    #expect(session.state == .playing, "still held, and that doesn't pause again")
    #expect(session.input.keys(at: 0).isEmpty)
  }

  @Test func fastPlayRunsFourFramesARefresh() async throws {
    let screen = try open(counter)
    screen.session.resume()
    try await screen.play()
    for (speed, trigger) in [(2, false), (4, false), (1, true)] {
      screen.session.speed = speed
      screen.session.input.pad(PadState(pressed: trigger ? [.r2] : []), map: .nintendo)
      let before = screen.session.framesPlayed
      try await screen.play()
      #expect(screen.session.framesPlayed - before == (trigger ? 4 : speed))
    }
    screen.session.speed = 3
    #expect(screen.session.speed == 1, "there is no such speed")
  }

  @Test func onlyNormalSpeedIsHeardAndNothingComesLater() async throws {
    let screen = try open(Data(tone))
    screen.session.resume()
    try await screen.play()  // starting up makes less than a frame of sound
    _ = soundWaiting(in: screen.session)
    try await screen.play(3)
    let heard = soundWaiting(in: screen.session)
    #expect(heard.contains { abs(Int($0)) > 1000 })
    #expect(abs(heard.count / 2 - (2009 + 3 * 800)) < 40, "silence to start on, then 800 pairs a frame")

    screen.session.speed = 4
    try await screen.play(10)
    #expect(soundWaiting(in: screen.session).isEmpty)
    screen.session.speed = 1
    try await screen.play()
    #expect(abs(soundWaiting(in: screen.session).count / 2 - (2009 + 800)) < 20, "one frame's sound, not eleven")
  }

  @Test func theGamesThreadEndsWithItsSession() async throws {
    // The thread keeps the loop, and the loop keeps its sound.
    weak var sound: SoundRing?
    do {
      let screen = try open(counter)
      screen.session.resume()
      try await screen.play(3)
      sound = screen.session.sound
      try #require(sound != nil)
    }
    try await waitUntil { sound == nil }
  }

  @Test func theDrawingThreadNeverSeesHalfAPicture() async throws {
    let screen = try open(counter)
    let session = screen.session
    session.resume()
    try await screen.play(3)  // the game is still setting up its first picture
    let isDone = Flag()
    defer { isDone.set() }  // or the task below would never end if a frame fails
    let drawing = Task.detached {
      var torn = 0
      while !isDone.isSet {
        session.withNewestPicture { picture in
          let pixels = picture.bindMemory(to: UInt32.self)
          if !pixels.allSatisfy({ $0 == pixels[0] }) { torn += 1 }
        }
      }
      return torn
    }
    try await screen.play(200)
    isDone.set()
    #expect(await drawing.value == 0)
  }
}

private final class Flag: Sendable {
  private let value = Atomic(false)
  var isSet: Bool { value.load(ordering: .relaxed) }
  func set() { value.store(true, ordering: .relaxed) }
}
