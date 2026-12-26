import CartridgeKit
import Foundation
import Testing

/// What a moment was made for.
enum MadeFor: CaseIterable { case thisGame, otherVersion, otherEmulator }
/// What became of the save beside a newer moment.
enum SaveIs: CaseIterable { case damaged, missing, older }

@Suite struct SaveFilesTests {
  private let folder = Folder()
  private let game = Data(repeating: 7, count: 32)
  private let old = Data(repeating: 1, count: 512), new = Data(repeating: 2, count: 512)

  private func moment(_ madeFor: MadeFor = .thisGame, save: Data) -> Moment {
    Moment(
      gameSHA256: madeFor == .otherVersion ? Data(count: 32) : game,
      mgbaCommit: madeFor == .otherEmulator ? Data(count: 20) : GameCore.emulatorCommit,
      stateVersion: GameCore.stateVersion, save: save, state: Data([4, 5]))
  }

  @Test func whatIsWrittenIsRead() throws {
    let empty = try folder.files.load(gameSHA256: game)
    #expect(empty.save == nil && empty.moment == nil && empty.number == 0)
    #expect(!empty.saveSetAside && !empty.momentSetAside)
    for (number, save) in [(1, old), (2, new)] as [(UInt64, Data)] {
      try folder.files.write(moment: moment(save: save), number: number)
      try folder.files.write(save: save, number: number)
      let kept = try folder.files.load(gameSHA256: game)
      #expect(kept.save == save)
      #expect(kept.moment == moment(save: save))
      #expect(kept.number == number)
    }
    #expect(folder.names == ["moment", "save"], "nothing left over from writing")
  }

  @Test func anyChangedByteOrLengthIsDamage() throws {
    try folder.files.write(save: Data([9, 8, 7]), number: 1)
    let whole = try #require(folder.bytes("save"))
    let place = folder.url.appending(path: "save")
    var broken = whole.indices.map { index in
      var bytes = whole
      bytes[index] ^= 0x10
      return bytes
    }
    broken += [Data(), whole.prefix(40), whole.prefix(48), whole.dropLast(), whole + [0]]
    for (count, bytes) in broken.enumerated() {
      try bytes.write(to: place)
      let kept = try folder.files.load(gameSHA256: game)
      #expect(kept.save == nil && kept.saveSetAside && kept.number == 0)
      #expect(folder.bytes("save.damaged-\(count + 1)") == bytes)
      #expect(folder.bytes("save") == nil)
    }
  }

  @Test(arguments: SaveIs.allCases, MadeFor.allCases)
  func theNewestSaveIsFoundInsideAMoment(save: SaveIs, madeFor: MadeFor) throws {
    if save != .missing { try folder.files.write(save: old, number: 4) }
    let damaged = save == .damaged ? try folder.damage("save") : nil
    try folder.files.write(moment: moment(madeFor, save: new), number: 5)
    let whole = folder.bytes("moment")

    let kept = try folder.files.load(gameSHA256: game)
    #expect(kept.save == new)
    #expect(kept.number == 5)
    #expect(kept.saveSetAside == (save == .damaged) && !kept.momentSetAside)
    #expect(folder.bytes("save.damaged-1") == damaged)
    #expect(kept.moment == (madeFor == .thisGame ? moment(save: new) : nil))
    if madeFor != .thisGame {
      #expect(folder.bytes("moment") == nil)
      #expect(folder.bytes("moment.other-1") == whole, "kept exactly as it was")
      let withoutIt = try folder.files.load(gameSHA256: game)
      #expect(withoutIt.save == new && withoutIt.number == 5, "the save no longer needs it")
      #expect(!withoutIt.saveSetAside)
    }
  }

  /// An ordinary leave, and then another version of the game or of the app.
  @Test(arguments: MadeFor.allCases) func aSaveAndAMomentWrittenTogetherBothCount(madeFor: MadeFor) throws {
    try folder.files.write(moment: moment(madeFor, save: new), number: 5)
    try folder.files.write(save: new, number: 5)
    let (save, whole) = (folder.bytes("save"), folder.bytes("moment"))
    let kept = try folder.files.load(gameSHA256: game)
    #expect(kept.save == new && kept.number == 5)
    #expect(!kept.saveSetAside && !kept.momentSetAside)
    #expect(kept.moment == (madeFor == .thisGame ? moment(save: new) : nil))
    #expect(folder.bytes("save") == save, "not written again")
    #expect(folder.bytes(madeFor == .thisGame ? "moment" : "moment.other-1") == whole)
    #expect(folder.names.count == 2)
  }

  @Test(arguments: MadeFor.allCases) func aNewerSaveBeatsAnOlderMoment(madeFor: MadeFor) throws {
    try folder.files.write(moment: moment(madeFor, save: old), number: 4)
    try folder.files.write(save: new, number: 5)
    let kept = try folder.files.load(gameSHA256: game)
    #expect(kept.save == new && kept.number == 5)
    #expect(kept.moment == nil, "going on from it would bring the old save back")
    #expect(!kept.saveSetAside && !kept.momentSetAside)
  }

  @Test(arguments: MadeFor.allCases) func aMomentWithoutASaveNeverReplacesOne(madeFor: MadeFor) throws {
    try folder.files.write(save: old, number: 4)
    try folder.files.write(moment: moment(madeFor, save: Data()), number: 5)
    let kept = try folder.files.load(gameSHA256: game)
    #expect(kept.save == old && kept.moment == nil && kept.number == 5)
  }

  /// No space, for one. A folder in the new file's place stands in for it.
  @Test func aSaveThatCantBeTakenOutOfAMomentStaysThereAndTheDamageIsStillNews() throws {
    try folder.files.write(save: old, number: 4)
    try folder.damage("save")
    try folder.files.write(moment: moment(.otherVersion, save: new), number: 5)
    let inTheWay = folder.url.appending(path: "save.new")
    try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
    let before = (folder.bytes("save"), folder.bytes("moment"))
    #expect(throws: (any Error).self) { try folder.files.load(gameSHA256: game) }
    #expect(folder.bytes("save") == before.0 && folder.bytes("moment") == before.1)

    try? FileManager.default.removeItem(at: inTheWay)
    let kept = try folder.files.load(gameSHA256: game)
    #expect(kept.save == new && kept.saveSetAside)
  }

  @Test func aFailedWriteTakesUpNoSpace() throws {
    // A folder can't be replaced by a file, so the last step fails.
    for name in ["save", "moment"] {
      try FileManager.default.createDirectory(
        at: folder.url.appending(path: name), withIntermediateDirectories: true)
    }
    #expect(throws: (any Error).self) { try folder.files.write(save: new, number: 1) }
    #expect(throws: (any Error).self) { try folder.files.write(moment: moment(save: new), number: 1) }
    #expect(folder.names == ["moment", "save"])
  }

  @Test func aFileThatCantBeFinishedIsRemoved() throws {
    let unfinished = folder.url.appending(path: "save.new")
    try folder.files.write(save: old, number: 1)
    try Data().write(to: unfinished)
    try FileManager.default.setAttributes([.posixPermissions: 0o200], ofItemAtPath: unfinished.path)
    #expect(throws: (any Error).self) { try folder.files.write(save: new, number: 2) }
    #expect(folder.names == ["save"])
  }

  @Test func aWriteTheAppDiedInTakesUpNoSpaceLater() throws {
    try folder.files.write(save: old, number: 1)
    for name in ["save.new", "moment.new"] { try Data(count: 9).write(to: folder.url.appending(path: name)) }
    #expect(try folder.files.load(gameSHA256: game).save == old)
    #expect(folder.names == ["save"])
  }

  @Test func aGameWithoutASaveStillGoesOn() throws {
    try folder.files.write(moment: moment(save: Data()), number: 1)
    let kept = try folder.files.load(gameSHA256: game)
    #expect(kept.save == nil && kept.moment == moment(save: Data()))
  }

  @Test func everyMomentForAnotherVersionIsKept() throws {
    for number in 1...3 as ClosedRange<UInt64> {
      try folder.files.write(moment: moment(.otherVersion, save: Data()), number: number)
      _ = try folder.files.load(gameSHA256: game)
    }
    #expect(folder.names == ["moment.other-1", "moment.other-2", "moment.other-3"])
  }

  @Test func whatCouldNotBeReadBackIsNotWritten() {
    let large = Data(count: Moment.maxSaveBytes + 1)
    #expect(throws: SaveFiles.Failure.wrongSize) { try folder.files.write(moment: moment(save: large), number: 1) }
    #expect(throws: SaveFiles.Failure.wrongSize) { try folder.files.write(save: large, number: 1) }
    #expect(throws: SaveFiles.Failure.wrongSize) { try folder.files.write(save: Data(), number: 1) }
    var withoutAState = moment(save: old)
    withoutAState.state = Data()
    #expect(throws: SaveFiles.Failure.wrongSize) { try folder.files.write(moment: withoutAState, number: 1) }
    #expect(folder.names.isEmpty)
  }

  @Test(arguments: ["save", "moment"]) func aFileThatCantBeReadStopsEverything(name: String) throws {
    try folder.files.write(moment: moment(save: old), number: 1)
    try folder.files.write(save: new, number: 2)
    let other = name == "save" ? "moment" : "save"
    let damaged = try folder.damage(other)
    let place = folder.url.appending(path: name)
    try FileManager.default.setAttributes([.posixPermissions: 0], ofItemAtPath: place.path)
    #expect(throws: SaveFiles.Failure.system(EACCES)) { try folder.files.load(gameSHA256: game) }
    #expect(folder.names == ["moment", "save"], "nothing moved, so the damage is still news next time")

    try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: place.path)
    let kept = try folder.files.load(gameSHA256: game)
    #expect(folder.bytes("\(other).damaged-1") == damaged)
    #expect(name == "save" ? kept.momentSetAside : kept.saveSetAside)
    #expect(kept.save == (name == "save" ? new : old))
  }

  /// A file that can't even be looked for isn't a missing one.
  @Test func aFolderThatCantBeSearchedStopsEverything() throws {
    try folder.files.write(save: new, number: 1)
    try FileManager.default.setAttributes([.posixPermissions: 0], ofItemAtPath: folder.url.path)
    #expect(throws: SaveFiles.Failure.system(EACCES)) { try folder.files.load(gameSHA256: game) }
    try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: folder.url.path)
    #expect(try folder.files.load(gameSHA256: game).save == new)

    let file = Folder()
    try Data().write(to: file.url)
    #expect(throws: SaveFiles.Failure.system(ENOTDIR)) { try file.files.load(gameSHA256: game) }
  }

  @Test func theFolderStaysOutOfBackups() throws {
    try folder.files.write(save: new, number: 1)
    let place = URL(fileURLWithPath: folder.url.path)
    #expect(try place.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup == true)
  }

  /// Stricter files are out of reach while the phone is locked. The folder here gives that to any file not told otherwise.
  @Test(.enabled("the screen is locked, or this disk has no file protection") { try passesOnProtection() })
  func bothFilesOpenOnceThePhoneHasBeenUnlocked() throws {
    try makeProtected(folder.url)
    try folder.files.write(moment: moment(save: new), number: 1)
    try folder.files.write(save: new, number: 1)
    #expect(try protection(folder.url.appending(path: "save")) == .completeUntilFirstUserAuthentication)
    #expect(try protection(folder.url.appending(path: "moment")) == .completeUntilFirstUserAuthentication)
  }
}

func passesOnProtection() throws -> Bool {
  let folder = Folder(), plain = folder.url.appending(path: "plain")
  do {
    try makeProtected(folder.url)
    try Data([1]).write(to: plain)
  } catch CocoaError.fileWriteNoPermission {
    return false  // The strictest files can't be made while the screen is locked.
  }
  return try protection(plain) == .complete
}

func makeProtected(_ folder: URL) throws {
  try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
  try (folder as NSURL).setResourceValue(URLFileProtection.complete, forKey: .fileProtectionKey)
}

func protection(_ place: URL) throws -> URLFileProtection? {
  try place.resourceValues(forKeys: [.fileProtectionKey]).fileProtection
}
