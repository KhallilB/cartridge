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

/// A folder of its own for each test, gone after it.
private final class Folder {
  let url = FileManager.default.temporaryDirectory.appending(path: "session-\(UUID().uuidString)")
  var files: SaveFiles { SaveFiles(folder: url) }
  deinit { try? FileManager.default.removeItem(at: url) }

  var names: [String] { ((try? FileManager.default.contentsOfDirectory(atPath: url.path)) ?? []).sorted() }
  func bytes(_ name: String) -> Data? { try? Data(contentsOf: url.appending(path: name)) }

  /// Changes one bit in the middle and returns the whole file as it is then.
  func damage(_ name: String) throws -> Data {
    let place = url.appending(path: name)
    var bytes = try Data(contentsOf: place)
    bytes[bytes.count / 2] ^= 1
    try bytes.write(to: place)
    return bytes
  }
}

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
    // 0x5A as `batteryGame` shows it: five bits of red, then green.
    #expect(second.colour[0] >> 3 == 0x5A & 31 && second.colour[1] >> 3 == 0x5A >> 5)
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
    try folder.files.write(moment: moment)
    try folder.files.write(save: Data(repeating: 0x21, count: 32 * 1024))
    let screen = try open(game)
    screen.session.resume()
    try await screen.play(20)
    #expect(screen.colour[0] >> 3 == 0x21 & 31 && screen.colour[1] >> 3 == 0x21 >> 5, "the game read the save")
  }

  @Test func aSaveThatCantBeWrittenIsSaid() async throws {
    try Data().write(to: folder.url)  // a file where the folder should go
    let session = try GameSession(game: counter, files: folder.files)
    session.leaveForeground()
    #expect(session.notice == .notKept)
  }

  @Test func anOldMomentNeverOutlivesANewerSave() async throws {
    let screen = try open(Data(batteryGame))
    screen.session.resume()
    screen.session.input.touch(.a, at: 0)
    try await screen.play(30)
    // A folder in its place, so the moment can't be written.
    try FileManager.default.createDirectory(
      at: folder.url.appending(path: "moment"), withIntermediateDirectories: true)
    screen.session.leaveForeground()
    #expect(screen.session.notice == .notKept)
    #expect(folder.bytes("save") != nil)
    #expect(!folder.names.contains("moment"))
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

  @Test func theDrawingThreadNeverSeesHalfAPicture() async throws {
    let screen = try open(counter)
    let session = screen.session
    session.resume()
    try await screen.play(3)  // the game is still setting up its first picture
    let isDone = Flag()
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

@Suite struct SessionFilesTests {
  private let folder = Folder()
  private let game = Data(repeating: 7, count: 32)

  private var moment: Moment {
    Moment(
      gameSHA256: game, mgbaCommit: GameCore.emulatorCommit, stateVersion: GameCore.stateVersion,
      save: Data([1, 2, 3]), state: Data([4, 5]))
  }

  @Test func whatIsWrittenIsRead() throws {
    let empty = try folder.files.load(gameSHA256: game)
    #expect(empty.save == nil && empty.moment == nil && !empty.saveSetAside && !empty.momentSetAside)
    for byte in [1, 2] as [UInt8] {
      try folder.files.write(save: Data(repeating: byte, count: 512))
      try folder.files.write(moment: moment)
      let kept = try folder.files.load(gameSHA256: game)
      #expect(kept.save == Data(repeating: byte, count: 512))
      #expect(kept.moment == moment)
    }
    #expect(folder.names == ["moment", "save"], "nothing left over from writing")
  }

  @Test func anyChangedByteOrLengthIsDamage() throws {
    try folder.files.write(save: Data([9, 8, 7]))
    let whole = try #require(folder.bytes("save"))
    let place = folder.url.appending(path: "save")
    var broken = whole.indices.map { index in
      var bytes = whole
      bytes[index] ^= 0x10
      return bytes
    }
    broken += [Data(), whole.prefix(40), whole.dropLast(), whole + [0]]
    for (count, bytes) in broken.enumerated() {
      try bytes.write(to: place)
      let kept = try folder.files.load(gameSHA256: game)
      #expect(kept.save == nil && kept.saveSetAside)
      #expect(folder.bytes("save.damaged-\(count + 1)") == bytes)
      #expect(folder.bytes("save") == nil)
    }
  }

  @Test func anotherGamesOrEmulatorsMomentIsLeftAlone() throws {
    var other = moment
    other.mgbaCommit = Data(count: 20)
    for (written, asked) in [(moment, Data(count: 32)), (other, game)] {
      try folder.files.write(moment: written)
      let kept = try folder.files.load(gameSHA256: asked)
      #expect(kept.moment == nil && !kept.momentSetAside)
      #expect(folder.names == ["moment"])
    }
  }

  @Test func whatCouldNotBeReadBackIsNotWritten() {
    var large = moment
    large.save = Data(count: Moment.maxSaveBytes + 1)
    #expect(throws: SaveFiles.Failure.tooLarge) { try folder.files.write(moment: large) }
    #expect(throws: SaveFiles.Failure.tooLarge) { try folder.files.write(save: large.save) }
    #expect(throws: SaveFiles.Failure.tooLarge) { try folder.files.write(save: Data()) }
    #expect(folder.names.isEmpty)
  }

  @Test func aSaveThatCantBeReadStopsEverything() throws {
    try FileManager.default.createDirectory(
      at: folder.url.appending(path: "save"), withIntermediateDirectories: true)
    #expect(throws: (any Error).self) { try folder.files.load(gameSHA256: game) }
  }
}
