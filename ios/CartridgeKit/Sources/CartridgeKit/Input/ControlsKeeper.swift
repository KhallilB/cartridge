import Foundation
import Observation

/// The settings in use, written to the phone after every change without waiting for that.
@MainActor @Observable public final class ControlsKeeper {
  public var settings: ControlSettings { didSet { if settings != oldValue { keep() } } }
  /// The last change couldn't be written, so it lasts only until the app closes.
  public private(set) var isNotKept = false
  private let file: ControlsFile
  private let queue = DispatchQueue(label: "Controls", qos: .utility)

  public init(folder: URL) {
    file = ControlsFile(folder: folder)
    settings = file.read()
  }

  /// Returns once every change is on the phone, or couldn't be.
  public func finish() { queue.sync {} }

  private func keep() {
    queue.async { [file, settings, weak self] in
      let isKept = (try? file.write(settings)) != nil
      DispatchQueue.main.async { self?.isNotKept = !isKept }
    }
  }
}

/// `controls.json`, written whole and swapped in.
private struct ControlsFile: Sendable {
  let folder: URL
  private var place: URL { folder.appending(path: "controls.json") }

  func read() -> ControlSettings { (try? Data(contentsOf: place)).flatMap(Self.settings) ?? ControlSettings() }

  func write(_ settings: ControlSettings) throws {
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let new = folder.appending(path: "controls.json.new")
    defer { unlink(new.path) }
    try Self.bytes(settings).write(to: new, options: .completeFileProtectionUntilFirstUserAuthentication)
    try setAsideWhatIsNotOurs()
    guard rename(new.path, place.path) == 0 else { throw SaveFiles.Failure.system(errno) }
  }

  /// A file that can't be read, or says something this version doesn't know, is kept under another name.
  private func setAsideWhatIsNotOurs() throws {
    guard FileManager.default.fileExists(atPath: place.path) else { return }
    if let old = try? Data(contentsOf: place), Self.isUnderstood(old) { return }
    let places = (1...).lazy.map { folder.appending(path: "controls.kept-\($0).json") }
    guard let free = places.first(where: { !FileManager.default.fileExists(atPath: $0.path) }) else { return }
    try FileManager.default.moveItem(at: place, to: free)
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
