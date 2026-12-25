import CartridgeKit
import Foundation
import Testing

@Suite struct SaveFilesTests {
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
