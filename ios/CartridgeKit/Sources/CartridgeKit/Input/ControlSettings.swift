import Foundation

/// How this player wants the controls. A file from a newer version is read in part, as `ControllerMap` is.
public struct ControlSettings: Codable, Equatable, Sendable {
  /// The keys on the screen, with the phone held one way.
  public struct Keys: Codable, Equatable, Sendable {
    /// 1 is the approved size. `ControllerLayout.sizes` are the ones that differ on a screen.
    public var size = 1.0 { didSet { size = Self.bring(size, inside: ControllerLayout.allSizes) ?? 1 } }
    /// 0.5 is the approved place. `ControllerLayout.heights` are the ones a screen has room for.
    public var height = 0.5 { didSet { height = Self.bring(height, inside: 0...1) ?? 0.5 } }

    public init() {}

    public init(from decoder: any Decoder) throws {
      let file = try decoder.container(keyedBy: CodingKeys.self)
      func number(_ key: CodingKeys, in range: ClosedRange<Double>) -> Double? {
        (try? file.decode(Double.self, forKey: key)).flatMap { Self.bring($0, inside: range) }
      }
      size = number(.size, in: ControllerLayout.allSizes) ?? size
      height = number(.height, in: 0...1) ?? height
    }

    /// Nil for what isn't a number.
    private static func bring(_ value: Double, inside range: ClosedRange<Double>) -> Double? {
      value.isNaN ? nil : value.clamped(to: range)
    }
  }

  public var upright = Keys(), sideways = Keys()
  public var haptics = true
  /// Only the kinds whose buttons were changed.
  private var controllers: [String: ControllerMap] = [:]

  public init() {}

  public init(from decoder: any Decoder) throws {
    let file = try decoder.container(keyedBy: CodingKeys.self)
    upright = (try? file.decode(Keys.self, forKey: .upright)) ?? upright
    sideways = (try? file.decode(Keys.self, forKey: .sideways)) ?? sideways
    haptics = (try? file.decode(Bool.self, forKey: .haptics)) ?? haptics
    guard let kinds = try? file.nestedContainer(keyedBy: Kind.self, forKey: .controllers) else { return }
    for kind in kinds.allKeys {
      controllers[kind.stringValue] = try? kinds.decode(
        ControllerMap.self, forKey: kind, configuration: .outOfTheBox(for: kind.stringValue))
    }
  }

  /// What the buttons of one kind of controller do, `AttachedPad.kind`.
  public subscript(kind: String) -> ControllerMap {
    get { controllers[kind] ?? .outOfTheBox(for: kind) }
    set { controllers[kind] = newValue == .outOfTheBox(for: kind) ? nil : newValue }
  }

  private struct Kind: CodingKey {
    let stringValue: String
    var intValue: Int? { nil }
    init(stringValue: String) { self.stringValue = stringValue }
    init?(intValue: Int) { nil }
  }
}
