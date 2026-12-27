import Foundation
import Observation
import Synchronization

/// The settings in use, written to the phone after every change without waiting for that.
@MainActor @Observable public final class ControlsKeeper {
  public var settings: ControlSettings { didSet { if settings != oldValue { keep() } } }
  /// The last change couldn't be written, so it lasts only until the app closes.
  public private(set) var isNotKept = false
  /// The file that was there gave nothing, so these are the defaults. False again once a change is kept.
  public private(set) var isNotRead = false
  /// The newest settings, until a write takes them. The ones before them are never written.
  private let next = Mutex<ControlSettings?>(nil)
  /// Only used on the queue, so nothing waits for it.
  private let file: Mutex<ControlsFile>
  private let queue: DispatchQueue

  public init(folder: URL, savesOn queue: DispatchQueue = DispatchQueue(label: "Controls", qos: .utility)) {
    self.queue = queue
    var file = ControlsFile(folder: folder)
    settings = file.read()
    isNotRead = file.isNotRead
    self.file = Mutex(file)
  }

  /// Returns once the last change is on the phone, or couldn't be. One that failed is tried once more.
  public func finish() { queue.sync { write(file.withLock { $0.unwritten }) } }

  private func keep() {
    next.withLock { $0 = settings }
    queue.async { [self] in write(next.withLock { $0.take() }) }
  }

  private nonisolated func write(_ settings: ControlSettings?) {
    guard let settings else { return }
    let isKept = file.withLock { (try? $0.write(settings)) != nil }
    DispatchQueue.main.async {
      self.isNotKept = !isKept
      if isKept { self.isNotRead = false }
    }
  }
}

/// `controls.json`, written whole and swapped in.
private struct ControlsFile {
  let folder: URL
  /// What the last write was given, if it failed.
  private(set) var unwritten: ControlSettings?
  /// It was there at launch and couldn't be read, so nothing in use came from it.
  private var isUnread = false
  /// It was there, and the defaults are in use in its place.
  private(set) var isNotRead = false
  private var place: URL { folder.appending(path: "controls.json") }

  init(folder: URL) { self.folder = folder }

  mutating func read() -> ControlSettings {
    do {
      let bytes = try Data(contentsOf: place)
      let settings = Self.settings(bytes) ?? ControlSettings()
      isNotRead = settings == ControlSettings() && !Self.isUnderstood(bytes)
      return settings
    } catch {
      isUnread = (error as? CocoaError)?.code != .fileReadNoSuchFile
      isNotRead = isUnread
      return ControlSettings()
    }
  }

  mutating func write(_ settings: ControlSettings) throws {
    unwritten = settings
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let new = folder.appending(path: "controls.json.new")
    defer { unlink(new.path) }
    try Self.bytes(settings).write(to: new, options: .completeFileProtectionUntilFirstUserAuthentication)
    try SaveFiles.sync(new)
    try setAsideWhatIsNotOurs()
    guard rename(new.path, place.path) == 0 else { throw SaveFiles.Failure.system(errno) }
    try SaveFiles.sync(folder)
    unwritten = nil
  }

  /// Kept under another name: a file that can't be read, couldn't be at launch, or says what this version doesn't know.
  private mutating func setAsideWhatIsNotOurs() throws {
    if FileManager.default.fileExists(atPath: place.path) {
      if !isUnread, let old = try? Data(contentsOf: place), Self.isUnderstood(old) { return }
      let places = (1...).lazy.map { [folder] in folder.appending(path: "controls.kept-\($0).json") }
      guard let free = places.first(where: { !FileManager.default.fileExists(atPath: $0.path) }) else { return }
      try FileManager.default.moveItem(at: place, to: free)
    }
    isUnread = false
  }

  private static func settings(_ bytes: Data) -> ControlSettings? {
    try? JSONDecoder().decode(ControlSettings.self, from: bytes)
  }

  private static func bytes(_ settings: ControlSettings) throws -> Data {
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
    return try encoder.encode(settings)
  }

  private static func isUnderstood(_ old: Data) -> Bool {
    guard let settings = settings(old), let again = try? bytes(settings),
      let before = try? JSONSerialization.jsonObject(with: old),
      let after = try? JSONSerialization.jsonObject(with: again)
    else { return false }
    return isAll(of: before, in: after)
  }

  private static func isAll(of old: Any, in new: Any) -> Bool {
    guard let old = old as? [String: Any], let new = new as? [String: Any] else {
      return (old as? NSObject) == (new as? NSObject)
    }
    return old.allSatisfy { name, value in new[name].map { isAll(of: value, in: $0) } ?? false }
  }
}
