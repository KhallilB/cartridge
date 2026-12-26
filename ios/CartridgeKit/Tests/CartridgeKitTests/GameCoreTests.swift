import CartridgeKit
import Foundation
import Testing

private let savedByte: UInt8 = 0x5A
private let bank = 64 * 1024
private let unlock = [Poke(0x5555, 0xAA), Poke(0x2AAA, 0x55)]
/// A whole command that changes nothing. It makes mGBA take the chip for one half its size.
private let doNothing = unlock + [Poke(0x5555, 0xF0)]
private let selectBank1 = unlock + [Poke(0x5555, 0xB0), Poke(0, 1)]
private let write0x42 = unlock + [Poke(0x5555, 0xA0), Poke(0, 0x42)]

/// When a plain `==` between large data fails, the test library lists every difference and runs out of memory.
private func same(_ one: Data?, _ other: Data?) -> Bool { one == other }

private func filled(_ byte: UInt8, _ count: Int) -> Data { Data(repeating: byte, count: count) }

extension GameCore {
  fileprivate func run(_ frames: Int, holding keys: KeySet = []) {
    for _ in 0..<frames { run(keys: keys) }
  }

  fileprivate var picture: Data { withPixels { Data($0) } }

  /// The byte that `batteryGame` found in its save when it started.
  fileprivate var byteReadAtBoot: UInt8 {
    // The colour is five bits of red, then three of the byte are the low bits of green.
    picture[0] >> 3 | (picture[1] >> 3) << 5
  }

  fileprivate func readSound(pairs: Int) -> [Int16] {
    var samples = [Int16](repeating: 0, count: pairs * 2)
    let read = samples.withUnsafeMutableBufferPointer { readSound(into: $0) }
    return Array(samples.prefix(read * 2))
  }
}

@Suite struct GameCoreTests {
  @Test func theGameSeesTheKeysHeldInEachFrame() throws {
    let core = try GameCore(game: Data(homebrew))
    core.run(60)
    #expect(same(core.picture, Data((0..<240 * 160).flatMap { _ in [255, 0, 0, 255] as [UInt8] })))
    core.run(15, holding: .a)
    #expect(same(core.picture, Data((0..<240 * 160).flatMap { _ in [0, 255, 0, 255] as [UInt8] })))
    core.run(15, holding: [.b, .select, .start, .right, .left, .up, .down, .r, .l])
    #expect(core.picture[0] == 255, "only A turns it green")
  }

  @Test func eachKeyHasTheDesktopsBit() {
    let keys: [KeySet] = [.a, .b, .select, .start, .right, .left, .up, .down, .r, .l]
    #expect(keys.map(\.rawValue) == (0..<10).map { 1 << $0 })
  }

  @Test func aFileThatIsNotAGameIsRefused() {
    for file in [Data(), Data(homebrew.prefix(0xBF)), filled(0xAA, 0xB2) + filled(0, 1) + filled(0xAA, 400)] {
      #expect(throws: GameCoreError.notAGame) { try GameCore(game: file) }
    }
  }

  @Test func aSaveIsReadByTheGameInANewCore() throws {
    let old = try GameCore(game: Data(batteryGame))
    old.run(3)
    #expect(old.byteReadAtBoot == 0xFF, "a blank chip")
    old.run(40, holding: .a)
    let save = try #require(old.save)
    #expect(save[0] == savedByte)

    let new = try GameCore(game: Data(batteryGame))
    new.run(3)
    try new.install(save: save)
    new.run(3)
    #expect(new.byteReadAtBoot == savedByte, "the game restarted and read it")
    #expect(same(new.save, save))
  }

  @Test func aSaveNeverGetsShorterThanTheOneInstalled() throws {
    let core = try GameCore(game: Data(batteryGame))
    let installed = filled(0x11, 1) + filled(0x77, 2 * bank - 1)
    try core.install(save: installed)
    #expect(same(core.save, installed), "before the chip is found")
    core.run(3)
    #expect(core.byteReadAtBoot == 0x11)
    #expect(same(core.save, installed), "mGBA found a chip of 32 KiB")
    core.run(5, holding: .a)
    let save = try #require(core.save)
    #expect(save[0] == savedByte, "new bytes win")
    #expect(same(save.dropFirst(32 * 1024), filled(0x77, 2 * bank - 32 * 1024)), "the rest stays")
  }

  @Test func aChipFoundLateStillGetsItsSave() throws {
    let core = try GameCore(game: Data(pokeGame(atBoot: doNothing, onA: selectBank1 + write0x42)))
    let installed = filled(0x77, 2 * bank)
    try core.install(save: installed)
    core.run(2)
    #expect(same(core.save, installed), "mGBA found one half of the chip")
    core.run(2, holding: .a)
    #expect(same(core.save, filled(0x77, bank) + filled(0x42, 1) + filled(0x77, bank - 1)), "then the other")
  }

  @Test func loadingAnOldStateKeepsTheCurrentSave() throws {
    let core = try GameCore(game: Data(batteryGame))
    let beforeTheChipIsFound = try core.saveState()
    core.run(3)
    let beforeSaving = try core.saveState()
    core.run(5, holding: .a)
    let save = try #require(core.save)
    #expect(save[0] == savedByte)
    for state in [beforeSaving, beforeTheChipIsFound] {
      try core.loadState(state)
      #expect(same(core.save, save))
      core.run(3)
      #expect(same(core.save, save))
    }
    #expect(core.byteReadAtBoot == savedByte, "the game started again and read it")
  }

  @Test func loadingAnOldStateKeepsASaveLongerThanTheChip() throws {
    let core = try GameCore(game: Data(batteryGame))
    try core.install(save: filled(0x77, 2 * bank))
    let undetected = try core.saveState()
    core.run(3)
    let detected = try core.saveState()
    core.run(5, holding: .a)
    core.run(2)
    let save = try #require(core.save)
    #expect(save[0] == savedByte && save.count == 2 * bank)
    for state in [detected, undetected] {
      try core.loadState(state)
      #expect(same(core.save, save))
      core.run(3)
      #expect(same(core.save, save))
    }
  }

  @Test(arguments: [bank, 2 * bank])
  func loadingAnOldStateNeverBringsBackReplacedBytes(installed: Int) throws {
    let core = try GameCore(game: Data(pokeGame(atBoot: doNothing, onA: selectBank1 + write0x42)))
    try core.install(save: filled(0x77, installed))
    let undetected = try core.saveState()
    core.run(2)
    core.run(2, holding: .a)
    let save = try #require(core.save)
    try #require(save.count == 2 * bank)
    #expect(save[bank] == 0x42)
    for _ in 0..<2 {
      try core.loadState(undetected)
      // The game's first command makes mGBA take the chip for one half its size again.
      core.run(2)
      #expect(same(core.save, save))
    }
  }

  @Test func loadingAStateKeepsWritingToTheHalfOfTheChipInUse() throws {
    let game = Data(pokeGame(atBoot: selectBank1, onA: write0x42))
    let first = try GameCore(game: game)
    first.run(2)
    let inBank1 = try first.saveState()

    let halfASave = filled(0x77, bank)
    let loaded = try GameCore(game: game)
    try loaded.install(save: halfASave)
    try loaded.loadState(inBank1)
    let resumed = try GameCore(game: game)
    try resumed.resume(state: inBank1, save: halfASave)
    for core in [loaded, resumed] {
      core.run(2, holding: .a)
      let save = try #require(core.save)
      try #require(save.count == 2 * bank)
      #expect(save[0] == 0x77, "the first half is untouched")
      #expect(save[bank] == 0x42)
    }
  }

  @Test(arguments: [(nil, 0), (nil, 3), (2 * bank, 0), (2 * bank, 3)] as [(Int?, Int)])
  func resumePutsBackTheMomentsOwnSaveAndGoesOnFromTheSameFrame(installed: Int?, frames: Int) throws {
    let core = try GameCore(game: Data(batteryGame))
    if let installed { try core.install(save: filled(0x77, installed)) }
    core.run(frames)
    let (state, save) = (try core.saveState(), core.save)
    core.run(3)
    let (nextState, nextPicture, nextSave) = (try core.saveState(), core.picture, core.save)

    core.run(20, holding: .a)
    #expect(core.save?.first == savedByte)
    let new = try GameCore(game: Data(batteryGame))
    let withAnotherSave = try GameCore(game: Data(batteryGame))
    try withAnotherSave.install(save: filled(0x11, 2 * bank))
    for core in [core, new, withAnotherSave] {
      try core.resume(state: state, save: save)
      #expect(same(core.save, save))
      core.run(3)
      #expect(same(try core.saveState(), nextState))
      #expect(same(core.picture, nextPicture))
      #expect(same(core.save, nextSave))
    }
  }

  @Test func aRefusedMomentStateOrSaveChangesNothing() throws {
    let core = try GameCore(game: Data(batteryGame))
    core.run(5, holding: .a)
    let (state, save) = (try core.saveState(), try #require(core.save))
    let other = filled(0x77, 100)
    for bad in [Data(), state.dropLast(), state + filled(0, 1), filled(0xA5, state.count)] {
      #expect(throws: GameCoreError.stateRefused) { try core.loadState(bad) }
      #expect(throws: GameCoreError.stateRefused) { try core.resume(state: bad, save: other) }
      #expect(throws: GameCoreError.self) { try core.resume(state: bad, save: nil) }
    }
    // Before another frame, or the game would write its save again.
    #expect(same(try core.saveState(), state))
    #expect(same(core.save, save))
    core.run(1)
    let (later, laterSave) = (try core.saveState(), core.save)
    #expect(throws: GameCoreError.saveRefused) { try core.install(save: Data()) }
    #expect(throws: GameCoreError.saveRefused) { try core.resume(state: state, save: Data()) }
    #expect(same(try core.saveState(), later))
    #expect(same(core.save, laterSave))
    #expect(same(laterSave, save))
  }

  @Test func aMomentThatLostItsSaveNeverBlanksTheChip() throws {
    let played = try GameCore(game: Data(batteryGame))
    played.run(3)
    let moment = try played.saveState()

    let core = try GameCore(game: Data(batteryGame))
    core.run(5, holding: .a)
    let (state, save) = (try core.saveState(), try #require(core.save))
    #expect(save[0] == savedByte)
    #expect(throws: GameCoreError.saveMissing) { try core.resume(state: moment, save: nil) }
    #expect(same(try core.saveState(), state))
    #expect(same(core.save, save))
  }

  @Test func aMomentFromBeforeTheFirstFrameNeedsItsSaveWhenTheChipIsKnown() throws {
    let game = Data(try playTestGame())
    let saved = filled(3, 1) + filled(0x77, 2 * bank - 1)
    let first = try GameCore(game: game)
    try first.install(save: saved)
    let moment = try first.saveState()

    let core = try GameCore(game: game)
    let state = try core.saveState()
    #expect(throws: GameCoreError.saveMissing) { try core.resume(state: moment, save: nil) }
    #expect(same(try core.saveState(), state))
    #expect(same(core.save, filled(0xFF, 2 * bank)))
    try core.resume(state: moment, save: saved)
    #expect(same(core.save, saved))
  }

  @Test func aMomentOfAGameWithoutASaveNeedsNone() throws {
    let core = try GameCore(game: Data(homebrew))
    core.run(3)
    let moment = try core.saveState()
    core.run(3, holding: .a)
    try core.resume(state: moment, save: nil)
    #expect(same(try core.saveState(), moment))
    #expect(core.save == nil)
  }

  @Test func aSaveCutFromTheMiddleOfAFileIsRead() throws {
    let file = filled(0, 100) + filled(0x11, 1) + filled(0x77, 32 * 1024 - 1)
    let core = try GameCore(game: Data(batteryGame))
    try core.install(save: file.dropFirst(100))
    core.run(3)
    #expect(core.byteReadAtBoot == 0x11)
    #expect(same(core.save, file.dropFirst(100)))
  }

  @Test func aNewGameNeverStartsWithTheLastGamesSave() throws {
    do {
      let last = try GameCore(game: Data(batteryGame))
      try last.install(save: filled(0x77, 2 * bank))
      last.run(3)
    }
    let next = try GameCore(game: Data(batteryGame))
    #expect(next.save == nil)
    next.run(3)
    #expect(next.byteReadAtBoot == 0xFF)
    #expect(same(next.save, filled(0xFF, 32 * 1024)))
    let withoutASave = try GameCore(game: Data(homebrew))
    withoutASave.run(3)
    #expect(withoutASave.save == nil)
  }

  @Test func soundKeepsItsRateAfterAReset() throws {
    let core = try GameCore(game: Data(tone))
    for _ in 0..<2 {
      core.run(10)
      _ = core.readSound(pairs: 4096)
      var heard: [Int16] = []
      for _ in 0..<60 {
        core.run(1)
        heard += core.readSound(pairs: 4096)
      }
      // 60 frames last 1.0045 seconds.
      #expect(abs(heard.count / 2 - 48_216) < 50)
      #expect(try #require(heard.max()) > 1_000)
      try core.install(save: filled(0, 1))
    }
  }

  @Test func soundNeverRunsPastTheRoomGiven() throws {
    let core = try GameCore(game: Data(tone))
    core.run(2)
    #expect(core.readSound(pairs: 0).isEmpty)
    var odd = [Int16](repeating: 77, count: 101)
    #expect(odd.withUnsafeMutableBufferPointer { core.readSound(into: $0) } == 50)
    #expect(odd.last == 77, "half a pair is left alone")
    #expect(core.readSound(pairs: 100).count == 200)
  }

  @Test func theVersionAndCommitAreTheOnesTheDesktopUses() throws {
    let settings = try String(contentsOf: repository.appending(path: "third_party/mgba-build.txt"), encoding: .utf8)
    let commit = GameCore.emulatorCommit
    #expect(commit.count == 20)
    #expect(settings.hasPrefix("commit \(commit.map { String(format: "%02x", $0) }.joined())\n"))
    #expect(GameCore.stateVersion == 7)
  }
}
