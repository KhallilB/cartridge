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
  private var isWaitingForRelease = false

  public init() {}

  /// The keys fingers hold now.
  public mutating func touch(_ keys: KeySet, at time: Double) {
    if !isWaitingForRelease {
      for (_, key) in KeySet.names where keys.contains(key) && !touched.contains(key) {
        earliestRelease[key] = time + Self.shortestTap
      }
    }
    touched = keys
    stopWaitingIfReleased()
  }

  /// The controller's buttons now, or nil once it has gone.
  public mutating func pad(_ state: PadState?, map: ControllerMap) {
    padState = state ?? PadState()
    self.map = map
    stopWaitingIfReleased()
  }

  /// The keys a keyboard holds now.
  public mutating func keyboard(_ keys: KeySet) {
    typed = keys
    stopWaitingIfReleased()
  }

  /// Presses nothing until every button has been let go. Used when the game stops or something opens over it.
  public mutating func holdUntilReleased() {
    earliestRelease = [:]
    isWaitingForRelease = true
    stopWaitingIfReleased()
  }

  public mutating func keys(at time: Double) -> KeySet {
    if isWaitingForRelease { return [] }
    earliestRelease = earliestRelease.filter { $0.value > time }
    return earliestRelease.keys.reduce(touched.union(typed).union(padKeys)) { $0.union($1) }
  }

  public var actions: Set<AppAction> {
    if isWaitingForRelease { return [] }
    return Set(AppAction.allCases.filter { action in map.actions[action.rawValue].map(padState.pressed.contains) ?? false })
  }

  private var padKeys: KeySet {
    var keys = stickKeys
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

  private mutating func stopWaitingIfReleased() {
    if touched.isEmpty && typed.isEmpty && padState.pressed.isEmpty && stickKeys.isEmpty { isWaitingForRelease = false }
  }
}
