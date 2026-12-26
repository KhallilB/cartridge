import Foundation

/// A controller's buttons by where they sit, whatever is printed on them.
public enum PadButton: String, Codable, CaseIterable, Sendable {
  case south, east, west, north, l1, r1, l2, r2, menu, options, l3, r3, up, down, left, right
}

public struct PadState: Equatable, Sendable {
  public var pressed: Set<PadButton>
  /// Right and up are positive.
  public var stick: SIMD2<Float>

  public init(pressed: Set<PadButton> = [], stick: SIMD2<Float> = .zero) {
    self.pressed = pressed
    self.stick = stick
  }
}

/// What a button can do besides press a key of the game.
public enum AppAction: String, Codable, CaseIterable, Sendable {
  case fast, tray, loadVersion
}

/// What each button of one kind of controller does. The defaults are `fixtures/shared/controller-defaults.json`.
public struct ControllerMap: Codable, Equatable, Sendable {
  public enum Job: Hashable, Sendable {
    case key(KeySet), action(AppAction)
  }

  // By name, so a file from a newer version can be read in part.
  public var keys: [String: PadButton]
  public var actions: [String: PadButton]
  /// How far the stick must pass on an axis before it counts.
  public var deadZone: Float

  public static let nintendo = ControllerMap(a: .east, b: .south)
  public static let xbox = ControllerMap(a: .south, b: .east)

  private init(a: PadButton, b: PadButton) {
    keys = [
      "a": a, "b": b, "select": .options, "start": .menu, "right": .right, "left": .left, "up": .up, "down": .down,
      "r": .r1, "l": .l1,
    ]
    actions = ["fast": .r2, "tray": .l2, "loadVersion": .r3]
    deadZone = 0.35
  }

  /// A button that can't be read gets its default back if that is free. Names this version doesn't know are dropped.
  public init(from decoder: any Decoder) throws {
    let file = try decoder.container(keyedBy: CodingKeys.self)
    let (keyTexts, actionTexts) = (
      try? file.decode([String: Lenient].self, forKey: .keys),
      try? file.decode([String: Lenient].self, forKey: .actions)
    )
    let defaults = decoder.userInfo[Self.fallback] as? ControllerMap ?? .nintendo
    self = defaults
    let zone = (try? file.decode(Float.self, forKey: .deadZone)) ?? deadZone
    deadZone = (0...0.95).contains(zone) ? zone : deadZone

    func entry(_ job: Job, _ name: String, in list: [String: Lenient]?) -> (job: Job, button: PadButton?)? {
      // In a list that can't be read, no button can.
      guard let list else { return (job, nil) }
      return list[name].map { (job, $0.button) }
    }
    let saved =
      KeySet.names.compactMap { entry(.key($0.key), $0.name, in: keyTexts) }
      + AppAction.allCases.compactMap { entry(.action($0), $0.rawValue, in: actionTexts) }
    keys = [:]
    actions = [:]
    // The buttons that can be read first. Each does one job, whatever the file says.
    let known = saved.compactMap { job, button in button.map { (job, $0) } }
    let unknown = saved.compactMap { job, button in button == nil ? defaults.button(for: job).map { (job, $0) } : nil }
    for (job, button) in known + unknown where self.job(of: button) == nil { set(button, for: job) }
  }

  /// The map in `saved`, with `fallback` for what can't be read.
  public static func read(_ saved: Data, orElse fallback: ControllerMap) -> ControllerMap {
    let decoder = JSONDecoder()
    decoder.userInfo[Self.fallback] = fallback
    return (try? decoder.decode(ControllerMap.self, from: saved)) ?? fallback
  }

  /// Where a decoder finds the map to fall back on.
  public static let fallback = CodingUserInfoKey(rawValue: "fallback")!

  public func button(for job: Job) -> PadButton? {
    switch job {
    case .key(let key): KeySet.names.first { $0.key == key }.flatMap { keys[$0.name] }
    case .action(let action): actions[action.rawValue]
    }
  }

  public func job(of button: PadButton) -> Job? {
    for (name, key) in KeySet.names where keys[name] == button { return .key(key) }
    return AppAction.allCases.first { actions[$0.rawValue] == button }.map(Job.action)
  }

  /// A button does one thing. Returns the job it had to give up, if any.
  @discardableResult
  public mutating func give(_ button: PadButton, to job: Job) -> Job? {
    let former = self.job(of: button)
    if former == job { return nil }
    if let former { set(nil, for: former) }
    set(button, for: job)
    return former
  }

  private mutating func set(_ button: PadButton?, for job: Job) {
    switch job {
    case .key(let key):
      if let name = KeySet.names.first(where: { $0.key == key })?.name { keys[name] = button }
    case .action(let action): actions[action.rawValue] = button
    }
  }
}

/// A button's name, or nil for anything this version can't read.
private struct Lenient: Decodable {
  let button: PadButton?

  init(from decoder: any Decoder) {
    button = (try? decoder.singleValueContainer().decode(String.self)).flatMap(PadButton.init)
  }
}
