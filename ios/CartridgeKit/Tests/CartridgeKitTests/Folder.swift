import CartridgeKit
import Foundation

/// A folder of its own for each test, gone after it.
final class Folder {
  let url = FileManager.default.temporaryDirectory.appending(path: "saves-\(UUID().uuidString)")
  var files: SaveFiles { SaveFiles(folder: url) }
  deinit { try? FileManager.default.removeItem(at: url) }

  var names: [String] { ((try? FileManager.default.contentsOfDirectory(atPath: url.path)) ?? []).sorted() }
  func bytes(_ name: String) -> Data? { try? Data(contentsOf: url.appending(path: name)) }

  /// Changes one bit in the middle and returns the whole file as it is then.
  @discardableResult func damage(_ name: String) throws -> Data {
    let place = url.appending(path: name)
    var bytes = try Data(contentsOf: place)
    bytes[bytes.count / 2] ^= 1
    try bytes.write(to: place)
    return bytes
  }
}
