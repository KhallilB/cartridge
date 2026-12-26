import Observation

/// The Controls screen: what it lists, where a controller's focus is and what a press does there.
/// iOS gives an iPhone app no focus from a controller, so this holds it.
@MainActor @Observable public final class ControlsMenu {
  public enum Row: Sendable { case done, size, height, haptics, reset }

  /// What the screen it lies on has room for.
  public struct Room: Equatable, Sendable {
    public var isSideways = false
    public var sizes, heights: ClosedRange<Double>?
    /// Some size leaves room to set the height, even if the one chosen now doesn't.
    public var canSetHeight = false

    public init() {}

    public init(_ layout: ControllerLayout) {
      (isSideways, sizes) = (layout.isSideways, layout.sizes)
      (heights, canSetHeight) = (layout.heights, layout.canSetHeight)
    }
  }

  public private(set) var isOpen = false
  public var room = Room()
  private var chosen = Row.haptics
  /// Called as it opens and closes: what is held then must press nothing in the game.
  @ObservationIgnored public var letGo: () -> Void = {}

  @ObservationIgnored private let controls: ControlsKeeper
  @ObservationIgnored private let controllers: ControllerWatcher
  @ObservationIgnored private let now: () -> Double
  @ObservationIgnored private let sleep: @MainActor (Double) async -> Void
  /// What the controller holds, the stick's push among it.
  @ObservationIgnored private var held: Set<PadButton> = []
  @ObservationIgnored private var stickPush: PadButton?
  @ObservationIgnored private var repeating: (push: PadButton, task: Task<Void, Never>)?

  /// `now` is the time in seconds, and `sleep` waits until such a time. A test hands in its own.
  public init(
    controls: ControlsKeeper, controllers: ControllerWatcher, now: @escaping () -> Double,
    sleep: @escaping @MainActor (Double) async -> Void
  ) {
    (self.controls, self.controllers, self.now, self.sleep) = (controls, controllers, now, sleep)
  }

  isolated deinit { repeating?.task.cancel() }

  /// From the top. Beside a real controller the screen has no keys, so none are set.
  public var rows: [Row] {
    if controllers.active != nil { return [.done, .haptics] }
    var rows: [Row] = [.done]
    if room.sizes != nil { rows.append(.size) }
    if room.canSetHeight { rows.append(.height) }
    rows.append(.haptics)
    if rows.count > 2 { rows.append(.reset) }
    return rows
  }

  public var focus: Row {
    get { rows.contains(chosen) ? chosen : .haptics }
    set { chosen = newValue }
  }

  public func open() {
    guard !isOpen else { return }
    (isOpen, chosen) = (true, .haptics)
    letGo()
  }

  public func close() {
    guard isOpen else { return }
    isOpen = false
    rest()
    letGo()
  }

  /// The app is left, so nothing goes on by itself.
  public func rest() {
    repeating?.task.cancel()
    repeating = nil
  }

  // MARK: Values

  private var keys: ControlSettings.Keys {
    get { room.isSideways ? controls.settings.sideways : controls.settings.upright }
    set {
      if room.isSideways { controls.settings.sideways = newValue } else { controls.settings.upright = newValue }
    }
  }

  public func reset() { keys = ControlSettings.Keys() }

  /// The ends of size or height, or nil when there is nothing to choose.
  public func range(_ row: Row) -> ClosedRange<Double>? {
    row == .size ? room.sizes : room.heights
  }

  /// Size or height as shown: the stored one brought inside its ends.
  public func value(_ row: Row) -> Double {
    let stored = row == .size ? keys.size : keys.height
    return range(row).map { stored.clamped(to: $0) } ?? stored
  }

  /// What a slider says. The stored value stays until the one shown moves.
  public func set(_ row: Row, to value: Double) {
    guard range(row) != nil, value != self.value(row) else { return }
    if row == .size { keys.size = value } else { keys.height = value }
  }

  // MARK: By controller

  /// Every state of the controller, also while closed, so a button held since before is no new press.
  /// `canOpen` says the game was paused before this one.
  public func read(_ pad: PadState?, canOpen: Bool) {
    let map = controls.settings[controllers.active?.kind ?? ""]
    var pressed = pad?.pressed ?? []
    stickPush = pad.flatMap { push(of: $0.stick, zone: map.deadZone) }
    if let stickPush { pressed.insert(stickPush) }
    let new = pressed.subtracting(held)
    held = pressed
    if let repeating, !held.contains(repeating.push) { rest() }

    func isNew(_ job: ControllerMap.Job) -> Bool { map.button(for: job).map(new.contains) ?? false }
    guard isOpen else {
      if canOpen, isNew(.action(.tray)) { open() }
      return
    }
    if isNew(.key(.b)) { return close() }
    if isNew(.key(.a)) { return press() }
    if let push = [PadButton.up, .down, .left, .right].first(where: new.contains) {
      step(push)
      goOn(push)
    }
  }

  /// The way the stick leans most. It must come well back before it can push again.
  private func push(of stick: SIMD2<Float>, zone: Float) -> PadButton? {
    let isAcross = abs(stick.x) > abs(stick.y)
    let way: PadButton = isAcross ? (stick.x > 0 ? .right : .left) : (stick.y > 0 ? .up : .down)
    let reach = max(abs(stick.x), abs(stick.y))
    return reach > zone || way == stickPush && reach > zone / 2 ? way : nil
  }

  private func press() {
    switch focus {
    case .done: close()
    case .haptics: controls.settings.haptics.toggle()
    case .reset: reset()
    case .size, .height: break
    }
  }

  private func step(_ push: PadButton) {
    switch push {
    case .up, .down:
      let rows = rows
      let index = (rows.firstIndex(of: focus) ?? 0) + (push == .up ? -1 : 1)
      if rows.indices.contains(index) { focus = rows[index] }
    default:
      if focus == .haptics { controls.settings.haptics = push == .right }
    }
  }

  /// A push that stays steps again, after a moment and then steadily.
  private func goOn(_ push: PadButton) {
    rest()
    // Read now: the task may start much later.
    var end = now() + 0.4
    let task = Task { [weak self, now, sleep] in
      while true {
        await sleep(end)
        guard !Task.isCancelled, let self else { return }
        step(push)
        end = now() + 0.12
      }
    }
    repeating = (push, task)
  }
}
