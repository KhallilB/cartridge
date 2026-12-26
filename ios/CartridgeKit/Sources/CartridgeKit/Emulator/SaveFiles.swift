import CryptoKit
import Foundation

/// One game's save and moment on the phone, each checksummed and replaced whole, as ADR-0009 does on the desktop.
/// Each file has a number. The highest is the newest, and a save and a moment written together share theirs.
public struct SaveFiles: Sendable {
  public enum Failure: Error, Equatable, Sendable {
    case tooLarge
    case system(Int32)
  }

  public struct Loaded: Sendable {
    /// The newest good save, even when only a moment had it.
    public var save: Data?
    /// Nil when there is a newer save to start from, or when it can't run here.
    public var moment: Moment?
    /// The highest number read. The next one written must be higher.
    public var number: UInt64 = 0
    /// These were damaged and are kept under another name.
    public var saveSetAside = false, momentSetAside = false
    fileprivate var saveIsOnlyInMoment = false
  }

  private struct Kind {
    let name: String
    let magic: Data
    let maxBytes: Int
  }

  // The last byte is the format's version.
  private static let save = Kind(name: "save", magic: Data("CRTPSAV1".utf8), maxBytes: Moment.maxSaveBytes)
  private static let moment = Kind(
    name: "moment", magic: Data("CRTPMOM1".utf8), maxBytes: Moment.maxSaveBytes + Moment.maxStateBytes + 128)
  private static let checksumBytes = 32
  private static let numberBytes = 8

  private let folder: URL

  /// A folder of the game's own. Every version of the game shares it.
  public init(folder: URL) {
    self.folder = folder
  }

  public func write(save: Data, number: UInt64) throws {
    guard (1...Moment.maxSaveBytes).contains(save.count) else { throw Failure.tooLarge }
    try write(save, number: number, as: Self.save)
  }

  /// Refuses a moment that couldn't be read back.
  public func write(moment: Moment, number: UInt64) throws {
    guard moment.save.count <= Moment.maxSaveBytes, (1...Moment.maxStateBytes).contains(moment.state.count) else {
      throw Failure.tooLarge
    }
    try write(moment.bytes, number: number, as: Self.moment)
  }

  /// Throws when a file is there but can't be read. Going on would let a blank save replace it.
  public func load(gameSHA256: Data) throws -> Loaded {
    // Both are read before anything moves, so a failure here loses no news of damage.
    let (saveFile, momentFile) = (try read(Self.save), try read(Self.moment))
    for kind in [Self.save, Self.moment] { unlink(newFile(kind).path) }
    var loaded = Loaded()
    var momentGoesTo: String?

    switch saveFile {
    case .missing: break
    case .damaged: loaded.saveSetAside = true
    case .found(let number, let save): (loaded.number, loaded.save) = (number, save)
    }
    switch momentFile {
    case .missing: break
    case .damaged: momentGoesTo = "damaged"
    case .found(let number, let bytes):
      if let moment = try? Moment(bytes: bytes) {
        loaded.saveIsOnlyInMoment = !moment.save.isEmpty && (loaded.save == nil || number > loaded.number)
        if loaded.saveIsOnlyInMoment { loaded.save = moment.save }
        let isNewest = loaded.save == nil || !moment.save.isEmpty && number >= loaded.number
        if (try? moment.check(game: gameSHA256)) == nil {
          momentGoesTo = "other"
        } else if isNewest {
          loaded.moment = moment
        }
      } else {
        momentGoesTo = "damaged"
      }
      loaded.number = max(loaded.number, number)
    }

    // The save is whole on disk before the file that had it moves.
    let rescued = momentGoesTo != nil && loaded.saveIsOnlyInMoment ? loaded.save : nil
    if let rescued { try prepare(rescued, number: loaded.number, as: Self.save) }
    if loaded.saveSetAside { try setAside(Self.save, as: "damaged") }
    if rescued != nil { try putInPlace(Self.save) }
    if let momentGoesTo { try setAside(Self.moment, as: momentGoesTo) }
    loaded.momentSetAside = momentGoesTo == "damaged"
    return loaded
  }

  /// For a moment that `load` gave and the emulator turns down. A save found only in it is put on disk first.
  public func setMomentAside(_ loaded: inout Loaded) throws {
    if loaded.saveIsOnlyInMoment, let save = loaded.save { try write(save: save, number: loaded.number) }
    try setAside(Self.moment, as: "damaged")
    (loaded.moment, loaded.momentSetAside, loaded.saveIsOnlyInMoment) = (nil, true, false)
  }

  private enum Read {
    case missing, damaged
    case found(number: UInt64, Data)
  }

  private func read(_ kind: Kind) throws -> Read {
    let file: FileHandle
    do {
      file = try opened(folder.appending(path: kind.name))
    } catch Failure.system(ENOENT) {
      return .missing
    }
    defer { try? file.close() }
    let header = kind.magic.count + Self.checksumBytes
    let bytes = try file.read(upToCount: header + Self.numberBytes + kind.maxBytes + 1) ?? Data()
    let numbered = Data(bytes.dropFirst(header))
    let content = Data(numbered.dropFirst(Self.numberBytes))
    let isWhole =
      bytes.starts(with: kind.magic) && (1...kind.maxBytes).contains(content.count)
      && bytes.dropFirst(kind.magic.count).prefix(Self.checksumBytes) == Data(SHA256.hash(data: numbered))
    guard isWhole else { return .damaged }
    return .found(number: numbered.prefix(Self.numberBytes).reversed().reduce(0) { $0 << 8 | UInt64($1) }, content)
  }

  private func setAside(_ kind: Kind, as why: String) throws {
    let places = (1...).lazy.map { folder.appending(path: "\(kind.name).\(why)-\($0)") }
    guard let free = places.first(where: { !FileManager.default.fileExists(atPath: $0.path) }) else { return }
    try FileManager.default.moveItem(at: folder.appending(path: kind.name), to: free)
  }

  private func write(_ content: Data, number: UInt64, as kind: Kind) throws {
    try prepare(content, number: number, as: kind)
    try putInPlace(kind)
  }

  private func prepare(_ content: Data, number: UInt64, as kind: Kind) throws {
    try makeFolder()
    let new = newFile(kind)
    let numbered = withUnsafeBytes(of: number.littleEndian) { Data($0) } + content
    let bytes = kind.magic + Data(SHA256.hash(data: numbered)) + numbered
    do {
      try bytes.write(to: new, options: .completeFileProtectionUntilFirstUserAuthentication)
      try sync(new)
    } catch {
      // Half a file could take the space the next one needs.
      unlink(new.path)
      throw error
    }
  }

  private func putInPlace(_ kind: Kind) throws {
    guard rename(newFile(kind).path, folder.appending(path: kind.name).path) == 0 else {
      let failure = Failure.system(errno)
      unlink(newFile(kind).path)
      throw failure
    }
    try sync(folder)
  }

  private func sync(_ place: URL) throws {
    let file = try opened(place)
    defer { try? file.close() }
    // After fsync alone, a dead battery can still empty the drive's own memory.
    if fcntl(file.fileDescriptor, F_FULLFSYNC) == 0 { return }
    guard [ENOTSUP, ENOTTY, EINVAL].contains(errno), fsync(file.fileDescriptor) == 0 else {
      throw Failure.system(errno)
    }
  }

  private func opened(_ place: URL) throws -> FileHandle {
    let file = open(place.path, O_RDONLY)
    guard file >= 0 else { throw Failure.system(errno) }
    return FileHandle(fileDescriptor: file, closeOnDealloc: true)
  }

  private func newFile(_ kind: Kind) -> URL { folder.appending(path: "\(kind.name).new") }

  private func makeFolder() throws {
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    var (folder, values) = (folder, URLResourceValues())
    values.isExcludedFromBackup = true
    try folder.setResourceValues(values)
  }
}
