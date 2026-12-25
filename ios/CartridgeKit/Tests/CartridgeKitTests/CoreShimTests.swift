import CartridgeCore
import Foundation
import Testing

private let repository = URL(filePath: #filePath).appending(path: "../../../../..").standardized

private let keyA: UInt16 = 1 << 0
private let keyStart: UInt16 = 1 << 3

private struct Pixel: Hashable {
  var red, green, blue, alpha: UInt8
}

private let red = Pixel(red: 255, green: 0, blue: 0, alpha: 255)
private let blue = Pixel(red: 0, green: 0, blue: 255, alpha: 255)
private let green = Pixel(red: 0, green: 255, blue: 0, alpha: 255)
private let black = Pixel(red: 0, green: 0, blue: 0, alpha: 255)

private final class Player {
  let core: OpaquePointer

  init(sampleRate: UInt32 = 44_100) throws {
    core = try #require(cc_create(sampleRate))
  }

  convenience init(game: [UInt8], sampleRate: UInt32 = 44_100) throws {
    try self.init(sampleRate: sampleRate)
    try #require(cc_load_game(core, game, game.count))
  }

  deinit { cc_destroy(core) }

  func hold(_ keys: UInt16, frames: Int) {
    cc_set_keys(core, keys)
    for _ in 0..<frames { cc_run_frame(core) }
  }

  var picture: [Pixel] {
    let bytes = UnsafeBufferPointer(start: cc_pixels(core), count: 240 * 160 * 4)
    return stride(from: 0, to: bytes.count, by: 4).map {
      Pixel(red: bytes[$0], green: bytes[$0 + 1], blue: bytes[$0 + 2], alpha: bytes[$0 + 3])
    }
  }

  /// The play-test game's clock row: one block, 4 pixels apart, for each second past the minute.
  var secondsShown: Int {
    let row = picture[(150 * 240)..<(151 * 240)]
    return stride(from: row.startIndex, to: row.endIndex, by: 4).count { row[$0] != black }
  }

  func readSound(atMost pairs: Int = 4096) -> [Int16] {
    var samples = [Int16](repeating: 0, count: pairs * 2)
    let read = cc_read_sound(core, &samples, pairs)
    return Array(samples.prefix(read * 2))
  }

  func state() throws -> [UInt8] {
    var state = [UInt8](repeating: 0xA5, count: cc_state_size(core))
    try #require(cc_save_state(core, &state, state.count))
    return state
  }

  func save() -> [UInt8] {
    var save = [UInt8](repeating: 0, count: cc_copy_save(core, nil, 0))
    _ = cc_copy_save(core, &save, save.count)
    return save
  }
}

/// A made-up game with no logo: a header, then these words from 0xC0 on.
private func madeUpGame(code: String = "CHB0", _ words: [UInt32]) -> [UInt8] {
  func bytes(_ word: UInt32) -> [UInt8] { withUnsafeBytes(of: word.littleEndian, Array.init) }
  var game = bytes(0xEA00_002E) + [UInt8](repeating: 0, count: 156)
  game += Array("CARTRIDGE_HB".utf8) + Array(code.utf8) + Array("00".utf8) + [0x96]
  game += [UInt8](repeating: 0, count: 10)
  game.append(0 &- game[0xA0...0xBC].reduce(0x19, &+))
  return game + [0, 0] + words.flatMap(bytes)
}

/// The words of fixtures/homebrew/mod.rs: a red screen, green while A is held.
private let homebrew = madeUpGame([
  0xE3A0_0301, 0xE3A0_1B01, 0xE381_1003, 0xE1C0_10B0, 0xE280_2E13, 0xE3A0_4406, 0xE1D2_30B0, 0xE313_0001,
  0x03A0_6E3E, 0x13A0_601F, 0xE1A0_7004, 0xE3A0_5C96, 0xE0C7_60B2, 0xE255_5001, 0x1AFF_FFFC, 0xEAFF_FFF5,
])

/// The words of `build_tone_rom` in src-tauri/src/emulator/test_rom.rs: a steady 440 Hz note.
private let tone = madeUpGame([
  0xE3A0_0301, 0xE3A0_1080, 0xE1C0_18B4, 0xE3A0_1CFF, 0xE381_1077, 0xE1C0_18B0, 0xE3A0_1002, 0xE1C0_18B2,
  0xE3A0_1A0F, 0xE381_1080, 0xE1C0_16B2, 0xE3A0_1C86, 0xE381_10D6, 0xE1C0_16B4, 0xEAFF_FFFE,
])

private let blueScreen: [UInt32] = [
  0xE3A0_0405, 0xE3A0_1B1F, 0xE1C0_10B0, 0xE3A0_0301, 0xE3A0_1000, 0xE1C0_10B0, 0xEAFF_FFFE,
]
/// mGBA takes a game that starts with a jump like this for a multiboot one, which runs from memory.
private let blueMultiboot = madeUpGame([0xEA00_0002, 0, 0, 0] + blueScreen)

/// The desktop's play-test game, its words read from the Rust file that holds them.
private func playTestGame() throws -> [UInt8] {
  let source = try String(contentsOf: repository.appending(path: "fixtures/play_test/mod.rs"), encoding: .utf8)
  let program = try #require(source.firstMatch(of: /const PROGRAM: \[u32; (\d+)\] = \[([^\]]+)\]/))
  let words = program.2.matches(of: /0x([0-9A-F]{8})/).compactMap { UInt32($0.1, radix: 16) }
  try #require(words.count == Int(program.1))
  let game = madeUpGame(code: "CTPT", words)
  return game + [UInt8](repeating: 0, count: 2048 - game.count)
}

@Suite struct CoreShimTests {
  @Test func theScreenIsRedAndTurnsGreenWhileAIsHeld() throws {
    let player = try Player(game: homebrew)
    player.hold(0, frames: 60)
    #expect(Set(player.picture) == [red])
    player.hold(keyA, frames: 15)
    #expect(Set(player.picture) == [green])
    player.hold(0, frames: 15)
    #expect(Set(player.picture) == [red])
  }

  @Test func aFileThatIsNotAGameIsRefusedAndAGameCanStillBeLoaded() throws {
    let player = try Player()
    let garbage = [UInt8](repeating: 0xAA, count: 0xB2) + [0] + [UInt8](repeating: 0xAA, count: 400)
    for file in [[], [UInt8](homebrew.prefix(100)), [UInt8](homebrew.prefix(0xBF)), garbage] {
      #expect(!cc_load_game(player.core, file, file.count), "\(file.count) bytes")
      #expect(cc_state_size(player.core) == 0, "no game is loaded")
    }
    try #require(cc_load_game(player.core, homebrew, homebrew.count))
    player.hold(keyA, frames: 15)
    #expect(Set(player.picture) == [green])
  }

  @Test(arguments: [madeUpGame(blueScreen), blueMultiboot])
  func aSecondGameIsRefusedAndTheFirstPlaysOn(second: [UInt8]) throws {
    let player = try Player(game: homebrew)
    player.hold(0, frames: 60)
    let firstSave = [UInt8](repeating: 0x77, count: 100)
    try #require(cc_load_save(player.core, firstSave, firstSave.count))
    let (picture, save, state) = (player.picture, player.save(), try player.state())

    #expect(!cc_load_game(player.core, second, second.count))
    #expect(player.picture == picture)
    #expect(player.save() == save)
    #expect(try player.state() == state)
    player.hold(keyA, frames: 15)
    #expect(Set(player.picture) == [green])
  }

  @Test func aNewCorePlaysTheNextGameAfterTheLastOneIsGone() throws {
    let clockGame = try playTestGame()
    func playClockGame() throws {
      let player = try Player()
      cc_fit_save_chip_and_clock(player.core, "CTPT")
      cc_pin_clock(player.core, 1_767_225_607)
      try #require(cc_load_game(player.core, clockGame, clockGame.count))
      player.hold(0, frames: 3)
      #expect(player.secondsShown == 7)
    }
    func playMultibootGame() throws {
      let player = try Player(game: blueMultiboot)
      #expect(player.save().isEmpty)
      player.hold(0, frames: 20)
      #expect(Set(player.picture) == [blue])
    }
    try playClockGame()
    try playMultibootGame()
    try playClockGame()
  }

  @Test func aLoadedSaveIsKeptWholeUntilTheGameUsesItsSaveChip() throws {
    let player = try Player(game: homebrew)
    #expect(player.save().isEmpty)
    let save = [UInt8](repeating: 0x77, count: 100)
    #expect(cc_load_save(player.core, save, save.count))
    player.hold(0, frames: 20)
    #expect(player.save() == save)
    let newer = [UInt8](repeating: 0x11, count: 200)
    #expect(cc_load_save(player.core, newer, newer.count))
    #expect(player.save() == newer)
  }

  @Test func aStateThatIsDamagedOrTheWrongLengthIsRefusedAndTheGameIsUntouched() throws {
    let player = try Player(game: homebrew)
    player.hold(0, frames: 60)
    let state = try player.state()
    for length in [0, state.count - 1, state.count + 1] {
      var other = [UInt8](repeating: 0, count: length)
      #expect(!cc_save_state(player.core, &other, length), "\(length) bytes")
      #expect(!cc_load_state(player.core, state + [0], length), "\(length) bytes")
    }
    let junk = [UInt8](repeating: 0xA5, count: state.count)
    #expect(!cc_load_state(player.core, junk, junk.count))
    #expect(try player.state() == state, "nothing of the junk is left")
  }

  @Test func twoStatesOfOneMomentAreEqualAndTheGamePlaysOnFromThem() throws {
    let player = try Player(game: homebrew)
    player.hold(0, frames: 60)
    let moment = try player.state()
    #expect(try player.state() == moment)

    player.hold(keyA, frames: 15)
    #expect(try player.state() != moment)
    let another = try Player(game: homebrew)
    for player in [player, another] {
      #expect(cc_load_state(player.core, moment, moment.count))
      #expect(try player.state() == moment)
      player.hold(0, frames: 2)
      #expect(Set(player.picture) == [red])
    }
  }

  @Test func theVersionAndCommitAreTheOnesTheDesktopUses() throws {
    let settings = try String(contentsOf: repository.appending(path: "third_party/mgba-build.txt"), encoding: .utf8)
    #expect(settings.hasPrefix("commit \(String(cString: cc_commit()))\n"))
    #expect(String(cString: cc_commit()).count == 40)
    #expect(cc_state_version() == 7)
  }

  @Test func aNoteIsHeardAtTheSamePitchAfterAReset() throws {
    let player = try Player(game: tone, sampleRate: 48_000)
    for _ in 0..<2 {
      player.hold(0, frames: 10)
      _ = player.readSound()
      var heard: [Int16] = []
      for _ in 0..<60 {
        player.hold(0, frames: 1)
        heard += player.readSound()
      }
      // 60 frames last 1.0045 seconds.
      #expect(abs(heard.count / 2 - 48_216) < 50)
      #expect(try #require(heard.max()) > 1_000)
      let left = stride(from: 0, to: heard.count, by: 2).map { heard[$0] > 0 }
      let waves = zip(left, left.dropFirst()).count { !$0 && $1 }
      #expect(abs(waves - 442) < 5)
      cc_reset(player.core)
    }
  }

  @Test func soundNeverRunsPastTheRoomGiven() throws {
    let player = try Player(game: tone)
    player.hold(0, frames: 2)
    #expect(player.readSound(atMost: 100).count == 200)
    #expect(player.readSound(atMost: 0).isEmpty)
    #expect(!player.readSound().isEmpty)
    #expect(player.readSound().isEmpty)
  }

  @Test func aMadeUpGameFittedWithASaveChipKeepsItsSave() throws {
    let game = try playTestGame()
    let player = try Player()
    cc_fit_save_chip_and_clock(player.core, "CTPT")
    try #require(cc_load_game(player.core, game, game.count))
    #expect(player.save() == [UInt8](repeating: 0xFF, count: 128 * 1024))
    player.hold(0, frames: 2)
    player.hold(keyStart, frames: 20)
    let save = player.save()
    #expect(save.count == 128 * 1024)
    #expect(save.first == 1, "one press of Start")

    var short = [UInt8](repeating: 0x77, count: 100)
    #expect(cc_copy_save(player.core, &short, short.count) == save.count)
    #expect(short == [UInt8](repeating: 0x77, count: 100), "a save is never cut short")

    let another = try Player()
    cc_fit_save_chip_and_clock(another.core, "CTPT")
    try #require(cc_load_game(another.core, game, game.count))
    another.hold(0, frames: 5)
    let playing = try another.state()
    #expect(cc_load_save(another.core, save, save.count))
    #expect(another.save() == save)
    #expect(!cc_load_save(another.core, save, 0))
    #expect(try another.state()[0x0..<0x100] == playing[0x0..<0x100], "the game was not reset")
  }

  @Test func aMadeUpGameShowsTheClockItIsGiven() throws {
    let player = try Player()
    cc_fit_save_chip_and_clock(player.core, "CTPT")
    let game = try playTestGame()
    try #require(cc_load_game(player.core, game, game.count))
    for seconds in [7, 31] {
      cc_pin_clock(player.core, 1_767_225_600 + Int64(seconds))
      cc_reset(player.core)
      player.hold(0, frames: 3)
      #expect(player.secondsShown == seconds)
    }
  }

  @Test func nothingCrashesBeforeAGameIsLoaded() throws {
    let player = try Player()
    let core = player.core
    var bytes = [UInt8](repeating: 0, count: 1 << 20)
    cc_reset(core)
    player.hold(keyA, frames: 2)
    #expect(Set(player.picture) == [black])
    #expect(player.readSound().isEmpty)
    #expect(cc_state_size(core) == 0)
    #expect(!cc_save_state(core, &bytes, 0) && !cc_save_state(core, &bytes, bytes.count))
    #expect(!cc_load_state(core, bytes, 0) && !cc_load_state(core, bytes, bytes.count))
    #expect(cc_copy_save(core, &bytes, bytes.count) == 0)
    #expect(!cc_load_save(core, bytes, bytes.count))
    cc_pin_clock(core, 0)
    cc_destroy(nil)
  }
}
