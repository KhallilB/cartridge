/// Joins the screen's keys, VoiceOver, a controller and a keyboard into the keys the game sees.
public struct InputMixer: Sendable {
  /// The game reads its keys once a frame and can miss a shorter tap.
  private static let shortestTap = 0.080

  private var touched: KeySet = []
  /// When each key pressed on the screen may be let go.
  private var earliestRelease: [KeySet: Double] = [:]
  /// Held through VoiceOver, with no finger to lift. Whatever lets go of the rest drops these.
  private var kept: KeySet = []
  private var hasPad = false
  private var padState = PadState()
  private var map = ControllerMap.nintendo
  private var typed: KeySet = []
  /// These must let go of everything before they count again.
  private var waiting: Set<Source> = []

  private enum Source { case screen, pad, stick, keyboard }

  public init() {}

  /// The keys fingers hold now. One that VoiceOver holds is the finger's from then on, so lifting it lets go.
  public mutating func touch(_ keys: KeySet, at time: Double) {
    kept.subtract(keys)
    if !waiting.contains(.screen) {
      for (_, key) in KeySet.names where keys.contains(key) && !touched.contains(key) {
        press(key, at: time)
      }
    }
    touched = keys
    if keys.isEmpty { waiting.remove(.screen) }
  }

  /// VoiceOver's double tap: one press, or for a key it holds, letting go.
  public mutating func tap(_ key: KeySet, at time: Double) {
    if kept.contains(key) { keep(key, false) } else { press(key, at: time) }
  }

  /// VoiceOver's "Hold" and "Let go": keys down without a finger.
  public mutating func keep(_ keys: KeySet, _ isHeld: Bool) {
    kept.subtract(isHeld ? Self.opposites(of: keys) : keys)
    if isHeld { kept.formUnion(keys) }
  }

  private mutating func press(_ key: KeySet, at time: Double) {
    earliestRelease[key] = time + Self.shortestTap
    // No thumb presses both ways at once.
    if let other = Self.opposites[key] { earliestRelease[other] = nil }
  }

  private static let opposites: [KeySet: KeySet] = [.left: .right, .right: .left, .up: .down, .down: .up]
  private static func opposites(of keys: KeySet) -> KeySet {
    opposites.reduce(into: []) { if keys.contains($1.key) { $0.formUnion($1.value) } }
  }

  /// The controller's buttons now, or nil once it has gone.
  public mutating func pad(_ state: PadState?, map: ControllerMap) {
    if (state != nil) != hasPad { (hasPad, kept) = (state != nil, []) }
    padState = state ?? PadState()
    self.map = map
    countPadAgain()
  }

  private mutating func countPadAgain() {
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
    (earliestRelease, kept) = ([:], [])
    waiting = [.screen, .pad, .stick, .keyboard]
    touch(touched, at: 0)
    countPadAgain()
    keyboard(typed)
  }

  public mutating func keys(at time: Double) -> KeySet {
    earliestRelease = earliestRelease.filter { $0.value > time }
    var keys = earliestRelease.keys.reduce(KeySet()) { $0.union($1) }
    if !waiting.contains(.screen) { keys.formUnion(touched) }
    if !waiting.contains(.pad) { keys.formUnion(padKeys) }
    if !waiting.contains(.stick) { keys.formUnion(stickKeys) }
    if !waiting.contains(.keyboard) { keys.formUnion(typed) }
    if !kept.isEmpty { keys.formUnion(kept.subtracting(Self.opposites(of: keys))) }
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
