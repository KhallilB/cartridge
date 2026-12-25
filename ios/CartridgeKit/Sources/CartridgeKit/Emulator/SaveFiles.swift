import CryptoKit
import Foundation

/// One game's save and moment on the phone, each checksummed and replaced whole, as ADR-0009 does on the desktop.
public struct SaveFiles: Sendable {
  public enum Failure: Error, Equatable, Sendable {
    case tooLarge
    case system(Int32)
  }

  public struct Loaded: Sendable {
    public var save: Data?
    public var moment: Moment?
    /// These were damaged and are kept under another name.
    public var saveSetAside = false, momentSetAside = false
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

  private let folder: URL

  /// A folder of the game's own. Every version of the game shares it.
  public init(folder: URL) {
    self.folder = folder
  }

  public func write(save: Data) throws {
    guard (1...Moment.maxSaveBytes).contains(save.count) else { throw Failure.tooLarge }
    try write(save, as: Self.save)
  }

  /// Refuses a moment too large to be read back.
  public func write(moment: Moment) throws {
    guard moment.save.count <= Moment.maxSaveBytes, moment.state.count <= Moment.maxStateBytes else {
      throw Failure.tooLarge
    }
    try write(moment.bytes, as: Self.moment)
  }

  /// For when a newer save was written without its moment.
  public func removeMoment() throws {
    let place = folder.appending(path: Self.moment.name)
    if FileManager.default.fileExists(atPath: place.path) { try FileManager.default.removeItem(at: place) }
  }

  /// Throws when a file is there but can't be read. Going on would let a blank save replace it.
  /// A moment made for another game or emulator is left out, and isn't damaged.
  public func load(gameSHA256: Data) throws -> Loaded {
    var loaded = Loaded()
    switch try read(Self.save) {
    case .missing: break
    case .damaged: loaded.saveSetAside = true
    case .found(let save): loaded.save = save
    }
    switch try read(Self.moment) {
    case .missing: break
    case .damaged: loaded.momentSetAside = true
    case .found(let bytes):
      if let moment = try? Moment(bytes: bytes) {
        if (try? moment.check(game: gameSHA256)) != nil { loaded.moment = moment }
      } else {
        try setMomentAside()
        loaded.momentSetAside = true
      }
    }
    return loaded
  }

  /// For a moment that reads well and that the emulator still turns down.
  public func setMomentAside() throws {
    try setAside(Self.moment)
  }

  private enum Read {
    case missing, damaged
    case found(Data)
  }

  private func read(_ kind: Kind) throws -> Read {
    let place = folder.appending(path: kind.name)
    guard FileManager.default.fileExists(atPath: place.path) else { return .missing }
    let file = try FileHandle(forReadingFrom: place)
    defer { try? file.close() }
    let header = kind.magic.count + Self.checksumBytes
    let bytes = try file.read(upToCount: header + kind.maxBytes + 1) ?? Data()
    let content = Data(bytes.dropFirst(header))
    let isWhole =
      bytes.starts(with: kind.magic) && (1...kind.maxBytes).contains(content.count)
      && bytes.dropFirst(kind.magic.count).prefix(Self.checksumBytes) == Data(SHA256.hash(data: content))
    if isWhole { return .found(content) }
    try setAside(kind)
    return .damaged
  }

  private func setAside(_ kind: Kind) throws {
    let places = (1...).lazy.map { folder.appending(path: "\(kind.name).damaged-\($0)") }
    guard let free = places.first(where: { !FileManager.default.fileExists(atPath: $0.path) }) else { return }
    try FileManager.default.moveItem(at: folder.appending(path: kind.name), to: free)
  }

  private func write(_ content: Data, as kind: Kind) throws {
    try makeFolder()
    let place = folder.appending(path: kind.name)
    let new = folder.appending(path: "\(kind.name).new")
    let bytes = kind.magic + Data(SHA256.hash(data: content)) + content
    #if canImport(Darwin)
      try bytes.write(to: new, options: .completeFileProtectionUntilFirstUserAuthentication)
    #else
      try bytes.write(to: new)
    #endif
    let file = try FileHandle(forWritingTo: new)
    try file.synchronize()
    try file.close()
    guard rename(new.path, place.path) == 0 else { throw Failure.system(errno) }
  }

  private func makeFolder() throws {
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    #if canImport(Darwin)
      var (folder, values) = (folder, URLResourceValues())
      values.isExcludedFromBackup = true
      try folder.setResourceValues(values)
    #endif
  }
}
