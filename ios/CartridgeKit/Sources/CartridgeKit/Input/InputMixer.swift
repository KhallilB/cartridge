/// Joins the screen's keys, a controller and a keyboard into the keys the game sees.
public struct InputMixer: Sendable {
  /// The game reads its keys once a frame and can miss a shorter tap.
  private static let shortestTap = 0.080

  private var touched: KeySet = []
  /// When each key pressed on the screen may be let go.
  private var earliestRelease: [KeySet: Double] = [:]
  private var padState = PadState()
  private var map = ControllerMap.nintendo
  private var typed: KeySet = []
  /// These must let go of everything before they count again.
  private var waiting: Set<Source> = []

  private enum Source { case screen, pad, stick, keyboard }

  public init() {}

  /// The keys fingers hold now.
  public mutating func touch(_ keys: KeySet, at time: Double) {
    if !waiting.contains(.screen) {
      for (_, key) in KeySet.names where keys.contains(key) && !touched.contains(key) {
        earliestRelease[key] = time + Self.shortestTap
        // No thumb presses both ways at once.
        if let other = Self.opposites[key] { earliestRelease[other] = nil }
      }
    }
    touched = keys
    if keys.isEmpty { waiting.remove(.screen) }
  }

  private static let opposites: [KeySet: KeySet] = [.left: .right, .right: .left, .up: .down, .down: .up]

  /// The controller's buttons now, or nil once it has gone.
  public mutating func pad(_ state: PadState?, map: ControllerMap) {
    padState = state ?? PadState()
    self.map = map
    if padState.pressed.isEmpty { waiting.remove(.pad) }
    if stickKeys.isEmpty { waiting.remove(.stick) }
  }

  /// The keys a keyboard holds now.
  public mutating func keyboard(_ keys: KeySet) {
    typed = keys
    if keys.isEmpty { waiting.remove(.keyboard) }
  }

  /// What is held now presses nothing until it is let go. Used when the game stops or something opens over it.
  /// Each source waits for itself, so a worn stick can't silence the rest.
  public mutating func holdUntilReleased() {
    earliestRelease = [:]
    waiting = [.screen, .pad, .stick, .keyboard]
    touch(touched, at: 0)
    pad(padState, map: map)
    keyboard(typed)
  }

  public mutating func keys(at time: Double) -> KeySet {
    earliestRelease = earliestRelease.filter { $0.value > time }
    var keys = earliestRelease.keys.reduce(KeySet()) { $0.union($1) }
    if !waiting.contains(.screen) { keys.formUnion(touched) }
    if !waiting.contains(.pad) { keys.formUnion(padKeys) }
    if !waiting.contains(.stick) { keys.formUnion(stickKeys) }
    if !waiting.contains(.keyboard) { keys.formUnion(typed) }
    return keys
  }

  /// Whether a key is held on purpose. A worn stick can waver by itself, so sticks don't count.
  public func isPressed(at time: Double) -> Bool {
    var input = self
    input.padState.stick = .zero
    return !input.keys(at: time).isEmpty
  }

  /// The keys fingers hold, without the time a quick tap stays down. Nil while those must be let go first.
  public var fingers: KeySet? { waiting.contains(.screen) ? nil : touched }

  public var actions: Set<AppAction> {
    if waiting.contains(.pad) { return [] }
    return Set(AppAction.allCases.filter { map.button(for: .action($0)).map(padState.pressed.contains) ?? false })
  }

  private var padKeys: KeySet {
    var keys: KeySet = []
    for (name, key) in KeySet.names {
      if let button = map.keys[name], padState.pressed.contains(button) { keys.insert(key) }
    }
    return keys
  }

  private var stickKeys: KeySet {
    let (stick, zone) = (padState.stick, map.deadZone)
    var keys: KeySet = []
    if stick.x > zone { keys.insert(.right) }
    if stick.x < -zone { keys.insert(.left) }
    if stick.y > zone { keys.insert(.up) }
    if stick.y < -zone { keys.insert(.down) }
    return keys
  }
}
