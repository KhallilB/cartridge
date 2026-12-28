import CryptoKit
import Foundation

public enum GameLibraryError: Error, Equatable, Sendable {
  case missing, unreadable, empty, tooLarge, notAGame, noMemory
}

/// Imported games on this phone, each kept under its SHA-256 with its own save folder.
public struct GameLibrary: Sendable {
  public struct Entry: Equatable, Sendable {
    public let id: String
    public let gameURL: URL
    public let saveFolder: URL
  }

  public static let maxGameBytes = 33_554_432
  private let folder: URL

  public init(folder: URL) {
    self.folder = folder
  }

  /// Returns nil when no game is selected, the id is invalid, or the game file is missing.
  public func current() -> Entry? {
    guard let raw = try? Data(contentsOf: folder.appending(path: "current")),
      let id = String(data: raw, encoding: .utf8),
      id.count == 64, id.utf8.allSatisfy(Self.isLowerHex)
    else { return nil }
    let entryFolder = folder.appending(path: id)
    let gameURL = entryFolder.appending(path: "game")
    var isDirectory: ObjCBool = false
    guard FileManager.default.fileExists(atPath: gameURL.path, isDirectory: &isDirectory), !isDirectory.boolValue else {
      return nil
    }
    return Entry(id: id, gameURL: gameURL, saveFolder: entryFolder)
  }

  /// Validates a game before writing anything, then stores it and optionally switches `current()`.
  public func importGame(from url: URL, select shouldSelect: Bool = true) throws -> Entry {
    let data = try Self.readGame(from: url)
    do {
      _ = try GameCore(game: data)
    } catch .noMemory {
      throw GameLibraryError.noMemory
    } catch {
      throw GameLibraryError.notAGame
    }
    let id = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    let entryFolder = folder.appending(path: id)
    try Self.makeExcludedFolder(folder)
    try Self.makeExcludedFolder(entryFolder)
    let gameURL = entryFolder.appending(path: "game")
    try Self.writeAtomically(data, to: gameURL, in: entryFolder)
    let entry = Entry(id: id, gameURL: gameURL, saveFolder: entryFolder)
    if shouldSelect { try select(entry) }
    return entry
  }

  /// Marks an already-imported game as `current()`.
  public func select(_ entry: Entry) throws {
    try Self.makeExcludedFolder(folder)
    try Self.writeAtomically(Data(entry.id.utf8), to: folder.appending(path: "current"), in: folder)
  }

  /// Switches `current()` to a staged entry only after the running game saves cleanly.
  public func switchTo(_ entry: Entry, savingCurrent: () -> Bool) throws -> Bool {
    guard savingCurrent() else { return false }
    try select(entry)
    return true
  }

  private static func readGame(from url: URL) throws -> Data {
    let fd = open(url.path, O_RDONLY | O_NONBLOCK)
    guard fd >= 0 else { throw errno == ENOENT ? GameLibraryError.missing : GameLibraryError.unreadable }
    let handle = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
    defer { try? handle.close() }
    var info = stat()
    guard fstat(fd, &info) == 0, (info.st_mode & S_IFMT) == S_IFREG else { throw GameLibraryError.unreadable }
    if info.st_size == 0 { throw GameLibraryError.empty }
    if info.st_size > Int64(maxGameBytes) { throw GameLibraryError.tooLarge }
    let data: Data
    do {
      // Cap reads so a growing file cannot exhaust memory.
      data = try handle.read(upToCount: maxGameBytes + 1) ?? Data()
    } catch {
      throw GameLibraryError.unreadable
    }
    if data.isEmpty { throw GameLibraryError.empty }
    if data.count > maxGameBytes { throw GameLibraryError.tooLarge }
    return data
  }

  private static func makeExcludedFolder(_ url: URL) throws {
    try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
    var (target, values) = (url, URLResourceValues())
    values.isExcludedFromBackup = true
    try target.setResourceValues(values)
  }

  private static func writeAtomically(_ data: Data, to destination: URL, in folder: URL) throws {
    let temp = folder.appending(path: "\(destination.lastPathComponent).new")
    do {
      try data.write(to: temp, options: .completeFileProtectionUntilFirstUserAuthentication)
      try SaveFiles.sync(temp)
    } catch {
      unlink(temp.path)
      throw error
    }
    guard rename(temp.path, destination.path) == 0 else {
      let failure = SaveFiles.Failure.system(errno)
      unlink(temp.path)
      throw failure
    }
    try SaveFiles.sync(folder)
  }

  private static func isLowerHex(_ byte: UInt8) -> Bool {
    (UInt8(ascii: "0")...UInt8(ascii: "9")).contains(byte)
      || (UInt8(ascii: "a")...UInt8(ascii: "f")).contains(byte)
  }
}
