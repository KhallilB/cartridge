/// The game's ten keys. A set bit is a held key, in the order `src-tauri/src/emulator/core.rs` uses.
public struct KeySet: OptionSet, Hashable, Sendable {
  public let rawValue: UInt16

  public init(rawValue: UInt16) { self.rawValue = rawValue }

  public static let a = KeySet(rawValue: 1 << 0)
  public static let b = KeySet(rawValue: 1 << 1)
  public static let select = KeySet(rawValue: 1 << 2)
  public static let start = KeySet(rawValue: 1 << 3)
  public static let right = KeySet(rawValue: 1 << 4)
  public static let left = KeySet(rawValue: 1 << 5)
  public static let up = KeySet(rawValue: 1 << 6)
  public static let down = KeySet(rawValue: 1 << 7)
  public static let r = KeySet(rawValue: 1 << 8)
  public static let l = KeySet(rawValue: 1 << 9)

  /// Each key with its name in `fixtures/shared/keys.json`, lowest bit first.
  public static let names: [(name: String, key: KeySet)] = [
    ("a", .a), ("b", .b), ("select", .select), ("start", .start), ("right", .right),
    ("left", .left), ("up", .up), ("down", .down), ("r", .r), ("l", .l),
  ]
}
