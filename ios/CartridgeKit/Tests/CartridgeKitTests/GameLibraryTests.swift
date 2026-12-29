import CartridgeKit
import CryptoKit
import Foundation
import Testing

@Suite struct GameLibraryTests {
  private let folder = Folder()
  private var library: GameLibrary { GameLibrary(folder: folder.url) }

  private func writeSource(_ bytes: Data, name: String = "source.gba") throws -> URL {
    let dir = FileManager.default.temporaryDirectory.appending(path: "src-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let file = dir.appending(path: name)
    try bytes.write(to: file)
    return file
  }

  private func isExcludedFromBackup(_ url: URL) throws -> Bool {
    try url.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup == true
  }

  @Test func emptyLibraryHasNoCurrentGame() {
    #expect(library.current() == nil)
  }

  @Test func importingValidGamePersistsAndExcludesFromBackup() throws {
    let data = Data(homebrew)
    let source = try writeSource(data)
    defer { try? FileManager.default.removeItem(at: source.deletingLastPathComponent()) }
    let expectedID = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()

    let entry = try library.importGame(from: source)
    #expect(entry.id == expectedID)
    #expect(entry.gameURL == folder.url.appending(path: "\(expectedID)/game"))
    #expect(entry.saveFolder == folder.url.appending(path: expectedID))
    #expect(try Data(contentsOf: entry.gameURL) == data)
    #expect(try isExcludedFromBackup(folder.url))
    #expect(try isExcludedFromBackup(entry.saveFolder))

    let reloaded = GameLibrary(folder: folder.url)
    #expect(reloaded.current() == entry)
    #expect(folder.names == [expectedID, "current"])
  }

  @Test func importingSecondGameSwitchesCurrentAndKeepsFirstSeparate() throws {
    let firstSource = try writeSource(Data(homebrew), name: "first.gba")
    let secondSource = try writeSource(Data(tone), name: "second.gba")
    defer {
      try? FileManager.default.removeItem(at: firstSource.deletingLastPathComponent())
      try? FileManager.default.removeItem(at: secondSource.deletingLastPathComponent())
    }

    let first = try library.importGame(from: firstSource)
    let marker = first.saveFolder.appending(path: "save")
    try Data([1, 2, 3]).write(to: marker)

    let second = try library.importGame(from: secondSource)
    #expect(second.id != first.id)
    #expect(second.saveFolder != first.saveFolder)
    #expect(library.current() == second)
    #expect(try Data(contentsOf: first.gameURL) == Data(homebrew))
    #expect(try Data(contentsOf: marker) == Data([1, 2, 3]))
    #expect(try Data(contentsOf: second.gameURL) == Data(tone))
  }

  @Test func invalidImportsFailClosedOnEmptyAndPopulatedLibraries() throws {
    let dir = FileManager.default.temporaryDirectory.appending(path: "bad-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }

    let empty = dir.appending(path: "empty.gba")
    try Data().write(to: empty)
    let notAGame = dir.appending(path: "bad.gba")
    try Data("not a game".utf8).write(to: notAGame)
    let tooLarge = dir.appending(path: "big.gba")
    FileManager.default.createFile(atPath: tooLarge.path, contents: nil)
    let handle = try FileHandle(forWritingTo: tooLarge)
    try handle.truncate(atOffset: 33_554_433)
    try handle.close()
    let missing = dir.appending(path: "missing.gba")

    let cases: [(URL, GameLibraryError)] = [
      (empty, .empty), (notAGame, .notAGame), (tooLarge, .tooLarge), (missing, .missing), (dir, .unreadable),
    ]
    for (url, expected) in cases {
      #expect(throws: expected) { try library.importGame(from: url) }
    }
    #expect(!FileManager.default.fileExists(atPath: folder.url.path))
    #expect(library.current() == nil)

    let good = dir.appending(path: "good.gba")
    try Data(homebrew).write(to: good)
    let existing = try library.importGame(from: good)
    let namesBefore = folder.names
    for (url, expected) in cases {
      #expect(throws: expected) { try library.importGame(from: url) }
    }
    #expect(library.current() == existing)
    #expect(folder.names == namesBefore)
  }

  @Test func stagingWithoutSelectingPreservesCurrentUntilSelected() throws {
    let firstSource = try writeSource(Data(homebrew), name: "first.gba")
    let secondSource = try writeSource(Data(tone), name: "second.gba")
    defer {
      try? FileManager.default.removeItem(at: firstSource.deletingLastPathComponent())
      try? FileManager.default.removeItem(at: secondSource.deletingLastPathComponent())
    }

    let first = try library.importGame(from: firstSource)
    let second = try library.importGame(from: secondSource, select: false)
    #expect(library.current() == first)
    try library.select(second)
    #expect(library.current() == second)
  }

  @Test func invalidOrMissingCurrentFailsClosed() throws {
    try FileManager.default.createDirectory(at: folder.url, withIntermediateDirectories: true)
    let current = folder.url.appending(path: "current")
    for bad in ["../escape", "not-hex", String(repeating: "a", count: 64)] {
      try Data(bad.utf8).write(to: current)
      #expect(library.current() == nil)
    }
  }

  @MainActor @Test func switchingGamesSavesCurrentSessionAndPersistsSelection() throws {
    let firstSource = try writeSource(Data(homebrew), name: "first.gba")
    let secondSource = try writeSource(Data(tone), name: "second.gba")
    defer {
      try? FileManager.default.removeItem(at: firstSource.deletingLastPathComponent())
      try? FileManager.default.removeItem(at: secondSource.deletingLastPathComponent())
    }

    let first = try library.importGame(from: firstSource)
    let session = try GameSession(game: Data(contentsOf: first.gameURL), files: SaveFiles(folder: first.saveFolder))
    session.resume()
    let staged = try library.importGame(from: secondSource, select: false)
    #expect(try library.switchTo(staged, savingCurrent: { session.leaveForeground() }))
    #expect(GameLibrary(folder: folder.url).current() == staged)
    #expect(FileManager.default.fileExists(atPath: first.saveFolder.appending(path: "moment").path))
  }

  @MainActor @Test func switchingGamesPreservesCurrentSelectionWhenSaveFails() throws {
    let firstSource = try writeSource(Data(homebrew), name: "first.gba")
    let secondSource = try writeSource(Data(tone), name: "second.gba")
    defer {
      try? FileManager.default.removeItem(at: firstSource.deletingLastPathComponent())
      try? FileManager.default.removeItem(at: secondSource.deletingLastPathComponent())
    }

    let first = try library.importGame(from: firstSource)
    let session = try GameSession(game: Data(contentsOf: first.gameURL), files: SaveFiles(folder: first.saveFolder))
    session.resume()
    // Obstruct moment.new so leaveForeground() fails to persist the running game.
    try FileManager.default.createDirectory(
      at: first.saveFolder.appending(path: "moment.new"), withIntermediateDirectories: true)
    let staged = try library.importGame(from: secondSource, select: false)
    #expect(try !library.switchTo(staged, savingCurrent: { session.leaveForeground() }))
    #expect(GameLibrary(folder: folder.url).current() == first)
    #expect(session.notices.contains(.notKept))
  }
}
