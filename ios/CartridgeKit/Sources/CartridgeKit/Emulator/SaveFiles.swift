import CryptoKit
import Foundation

/// One game's save and moment on the phone, each checksummed and replaced whole, as ADR-0009 does on the desktop.
/// Each file has a number. The highest is the newest, and a save and a moment written together share theirs.
public struct SaveFiles: Sendable {
  public enum Failure: Error, Equatable, Sendable {
    case wrongSize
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
    /// What the file `save` holds. A newer moment can be ahead of it.
    var onDisk: Data?
    var standing = Standing.settled
  }

  /// How sure it is that the file `save` isn't half-made.
  /// Unless it is settled, `save.before` holds an earlier save, if there was one and it could be kept.
  enum Standing {
    case settled
    /// Not yet. Once the game has played on without changing it, it is.
    case unsettled
    /// The game started again from the file, so staying the same proves nothing. Only a new save can settle it.
    case doubtful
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
    guard (1...Moment.maxSaveBytes).contains(save.count) else { throw Failure.wrongSize }
    try write(save, number: number, as: Self.save)
  }

  /// Refuses a moment that couldn't be read back.
  public func write(moment: Moment, number: UInt64) throws {
    guard moment.save.count <= Moment.maxSaveBytes, (1...Moment.maxStateBytes).contains(moment.state.count) else {
      throw Failure.wrongSize
    }
    try write(moment.bytes, number: number, as: Self.moment)
  }

  /// Gives the file `save` a second name, so replacing it can't cost the player that save. The first one kept stays.
  func keepSaveBefore() throws {
    guard link(folder.appending(path: Self.save.name).path, saveBefore.path) == 0 else {
      if [EEXIST, ENOENT].contains(errno) { return }
      throw Failure.system(errno)
    }
    // On disk before `save` is replaced, even if the battery dies.
    try Self.sync(folder)
  }

  func dropSaveBefore() { unlink(saveBefore.path) }

  /// Throws when a file is there but can't be read. Going on would let a blank save replace it.
  /// `play` tries a moment that should run here. If it throws, the moment is set aside as damaged.
  /// With `onlySave`, a good moment stays where it is and isn't used.
  public func load(
    gameSHA256: Data, onlySave: Bool = false, play: (Moment) throws -> Void = { _ in }
  ) throws -> Loaded {
    // Reading, trying the moment and rescuing its save all come before any move, so a failure loses no news of damage.
    let (saveFile, momentFile) = (try read(Self.save), try read(Self.moment))
    for kind in [Self.save, Self.moment] { unlink(newFile(kind).path) }
    var loaded = Loaded()
    var momentGoesTo: String?
    var saveIsOnlyInMoment = false
    var wereWrittenTogether = false

    switch saveFile {
    case .missing: break
    case .damaged: loaded.saveSetAside = true
    case .found(let number, let save): (loaded.number, loaded.save, loaded.onDisk) = (number, save, save)
    }
    switch momentFile {
    case .missing: break
    case .damaged: momentGoesTo = "damaged"
    case .found(let number, let bytes):
      if let moment = try? Moment(bytes: bytes) {
        saveIsOnlyInMoment = !moment.save.isEmpty && (loaded.save == nil || number > loaded.number)
        if saveIsOnlyInMoment { loaded.save = moment.save }
        let isNewest = loaded.save == nil || !moment.save.isEmpty && number >= loaded.number
        if (try? moment.check(game: gameSHA256)) == nil {
          momentGoesTo = "other"
        } else if isNewest, !onlySave {
          do {
            try play(moment)
            loaded.moment = moment
            wereWrittenTogether = number == loaded.number
          } catch {
            momentGoesTo = "damaged"
          }
        }
      } else {
        momentGoesTo = "damaged"
      }
      loaded.number = max(loaded.number, number)
    }

    // The save is whole on disk before the file that had it moves, or the game starts from it.
    let rescued = (momentGoesTo != nil || onlySave) && saveIsOnlyInMoment ? loaded.save : nil
    if let rescued { try prepare(rescued, number: loaded.number, as: Self.save) }
    if loaded.saveSetAside { try setAside(Self.save, as: "damaged") }
    if let rescued {
      // It may be half-made. Without a second name for the older one, the newest still counts.
      if rescued != loaded.onDisk { try? keepSaveBefore() }
      try putInPlace(Self.save)
      loaded.onDisk = rescued
    }
    if let momentGoesTo { try setAside(Self.moment, as: momentGoesTo) }
    loaded.momentSetAside = momentGoesTo == "damaged"
    if FileManager.default.fileExists(atPath: saveBefore.path) {
      loaded.standing = wereWrittenTogether ? .unsettled : .doubtful
    }
    return loaded
  }

  private enum Read {
    case missing, damaged
    case found(number: UInt64, Data)
  }

  private func read(_ kind: Kind) throws -> Read {
    let file: FileHandle
    do {
      file = try Self.opened(folder.appending(path: kind.name))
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
      try Self.sync(new)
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
    try Self.sync(folder)
  }

  /// Returns once what is there is on the disk itself.
  static func sync(_ place: URL) throws {
    let file = try opened(place)
    defer { try? file.close() }
    // After fsync alone, a dead battery can still empty the drive's own memory.
    if fcntl(file.fileDescriptor, F_FULLFSYNC) == 0 { return }
    guard [ENOTSUP, ENOTTY, EINVAL].contains(errno), fsync(file.fileDescriptor) == 0 else {
      throw Failure.system(errno)
    }
  }

  private static func opened(_ place: URL) throws -> FileHandle {
    let file = open(place.path, O_RDONLY)
    guard file >= 0 else { throw Failure.system(errno) }
    return FileHandle(fileDescriptor: file, closeOnDealloc: true)
  }

  private var saveBefore: URL { folder.appending(path: "save.before") }

  private func newFile(_ kind: Kind) -> URL { folder.appending(path: "\(kind.name).new") }

  private func makeFolder() throws {
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    var (folder, values) = (folder, URLResourceValues())
    values.isExcludedFromBackup = true
    try folder.setResourceValues(values)
  }
}
