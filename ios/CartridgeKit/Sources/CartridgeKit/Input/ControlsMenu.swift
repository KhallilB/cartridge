import Observation

/// The Controls screen: what it lists, where a controller's focus is and what a press does there.
/// iOS gives an iPhone app no focus from a controller, so this holds it.
@MainActor @Observable public final class ControlsMenu {
  public enum Row: Hashable, Sendable {
    case done, size, height, haptics, xbox, reset
    case button(ControllerMap.Job)
  }

  public struct Swap: Equatable, Sendable {
    /// Nil when the controller has none for this job, and it borrows a free one.
    public let button: PadButton?
    public let had: ControllerMap.Job
    public let nowOn: PadButton?
    public init(button: PadButton?, had: ControllerMap.Job, nowOn: PadButton?) {
      (self.button, self.had, self.nowOn) = (button, had, nowOn)
    }
  }

  private static let jobs: [ControllerMap.Job] =
    KeySet.names.map { .key($0.key) } + [.action(.fast), .action(.loadVersion), .action(.tray)]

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
  /// The job whose row waits for a press.
  public private(set) var waiting: ControllerMap.Job?
  /// The jobs that lost their buttons in the last change, to say so.
  public private(set) var swaps: [Swap] = [] { didSet { isNewsInView = !swaps.isEmpty } }
  /// The news has not been followed by a push yet, so it is shown instead of the marked row.
  public private(set) var isNewsInView = false
  /// How the last wait ended.
  private var ending: String?
  private var chosen = Row.haptics
  /// Called as it opens, closes or changes a button: what is held then must press nothing in the game.
  @ObservationIgnored public var letGo: () -> Void = {}

  @ObservationIgnored private let controls: ControlsKeeper
  @ObservationIgnored private let controllers: ControllerWatcher
  @ObservationIgnored private let now: () -> Double
  @ObservationIgnored private let sleep: @MainActor (Double) async -> Void
  private static let ways: Set<PadButton> = [.up, .down, .left, .right]
  /// The ways the controller holds, by D-pad or stick.
  @ObservationIgnored private var held: Set<PadButton> = []
  @ObservationIgnored private var buttons: Set<PadButton> = []
  /// The controller a wait or its news is about.
  @ObservationIgnored private var changedPad: Int?
  /// The controller whose borrowed buttons were told.
  @ObservationIgnored private var toldPad: Int?
  /// What A and B borrowed before the last change, to stay there if they can.
  @ObservationIgnored private var borrowed: [ControllerMap.Job: PadButton] = [:]
  @ObservationIgnored private var expiry: Task<Void, Never>?
  @ObservationIgnored private var stickPush: PadButton?
  @ObservationIgnored private var repeating: (push: PadButton, task: Task<Void, Never>)?

  /// `now` is the time in seconds, and `sleep` waits until such a time. A test hands in its own.
  public init(
    controls: ControlsKeeper, controllers: ControllerWatcher, now: @escaping () -> Double,
    sleep: @escaping @MainActor (Double) async -> Void
  ) {
    (self.controls, self.controllers, self.now, self.sleep) = (controls, controllers, now, sleep)
  }

  isolated deinit {
    repeating?.task.cancel()
    expiry?.cancel()
  }

  /// From the top. Beside a real controller the screen has no keys, so none are set.
  public var rows: [Row] {
    if controllers.active != nil { return [.done, .haptics, .xbox] + Self.jobs.map(Row.button) + [.reset] }
    var rows: [Row] = [.done]
    if room.sizes != nil { rows.append(.size) }
    if room.canSetHeight { rows.append(.height) }
    rows.append(.haptics)
    if rows.count > 2 { rows.append(.reset) }
    return rows
  }

  public var focus: Row {
    get { rows.contains(chosen) ? chosen : .haptics }
    set { (chosen, isNewsInView) = (newValue, false) }
  }

  public func open() {
    guard !isOpen else { return }
    (isOpen, chosen, changedPad) = (true, .haptics, controller?.id)
    tellBorrowed()
    letGo()
  }

  public func close() {
    guard isOpen else { return }
    (isOpen, swaps) = (false, [])
    rest()
    letGo()
  }

  /// The app is left, so nothing goes on by itself.
  public func rest() {
    stopRepeating()
    cancel()
  }

  private func stopRepeating() {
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

  /// This controller's buttons as they came, or without one this way's size and height.
  public func reset() {
    guard controllers.active != nil else { return keys = ControlSettings.Keys() }
    cancel()
    (swaps, borrowed, toldPad) = ([], [:], nil)
    saved = .outOfTheBox(for: kind)
    tellBorrowed()
    letGo()
  }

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

  // MARK: Buttons

  public var controller: AttachedPad? { controllers.active }
  private var kind: String { controller?.kind ?? "" }
  /// What the player chose for controllers of this kind.
  private var saved: ControllerMap {
    get { controls.settings[kind] }
    set { controls.settings[kind] = newValue }
  }

  /// What the buttons of the one in use do. When it lacks A's or B's, that one borrows a free button.
  /// That is never saved, so another controller keeps what was chosen on it.
  public var map: ControllerMap {
    guard controller != nil else { return saved }
    var map = saved
    for job in Self.needed where present(map.button(for: job)) == nil {
      let free = PadButton.allCases.filter { present($0) != nil && map.job(of: $0) == nil }
      let button = free.first { $0 == borrowed[job] } ?? free.first { !borrowed.values.contains($0) } ?? free.first
      if let button { map.give(button, to: job) }
    }
    return map
  }

  /// Without these a controller can't work this screen.
  private static let needed: [ControllerMap.Job] = [.key(.a), .key(.b)]
  private var borrowing: [ControllerMap.Job] {
    let (saved, map) = (saved, map)
    return Self.needed.filter { saved.button(for: $0) != map.button(for: $0) }
  }

  /// Nil also when this controller lacks the job's button.
  public func button(for job: ControllerMap.Job) -> PadButton? { present(map.button(for: job)) }

  private func present(_ button: PadButton?) -> PadButton? {
    button.flatMap { controller?.buttons.contains($0) == false ? nil : $0 }
  }

  /// The next new press is this job's. Five seconds without one leaves it as it was.
  public func choose(_ job: ControllerMap.Job) {
    cancel()
    stopRepeating()
    focus = .button(job)
    (waiting, swaps, changedPad) = (job, [], controller?.id)
    let end = now() + 5
    expiry = Task { [weak self, sleep] in
      await sleep(end)
      if !Task.isCancelled { self?.giveUp(job) }
    }
  }

  private func giveUp(_ job: ControllerMap.Job) {
    cancel()
    let now = button(for: job).map { "is still on \(name($0))" } ?? "still has no button"
    ending = "No button was pressed. \(Self.title(job)) \(now)."
  }

  public func cancel() {
    expiry?.cancel()
    (expiry, waiting, ending) = (nil, nil, nil)
  }

  /// The right and bottom buttons are A and B the other way round.
  public var isXboxOrder: Bool {
    get { map.button(for: .key(.a)) == .south && map.button(for: .key(.b)) == .east }
    set {
      guard newValue != isXboxOrder else { return }
      cancel()
      let (a, b): (PadButton, PadButton) = newValue ? (.south, .east) : (.east, .south)
      // That A and B changed places is what the switch says.
      change([(a, .key(.a)), (b, .key(.b))], tellsOf: Self.jobs.filter { !Self.needed.contains($0) })
      changedPad = controller?.id
      letGo()
    }
  }

  /// Saves what the player gives, and tells which of `jobs` moved.
  /// A button in use swaps: what it did moves to the button the job had, borrowed or not.
  private func change(_ gifts: [(PadButton, ControllerMap.Job)], tellsOf jobs: [ControllerMap.Job]) {
    let old = map
    var next = saved
    borrowed = borrowing.reduce(into: [:]) { $0[$1] = old.button(for: $1) }
    for (button, job) in gifts {
      // Whoever borrowed it moves to the button this job leaves.
      for (key, lent) in borrowed where lent == button && key != job { borrowed[key] = old.button(for: job) }
      // A borrowed button isn't saved, and with two gifts it may be the other job's now.
      let had = [next.button(for: job)] + gifts.map { old.button(for: $0.1) }
      guard let loser = next.give(button, to: job) else { continue }
      if let spare = had.compactMap(present).first(where: { next.job(of: $0) == nil }) { next.give(spare, to: loser) }
    }
    saved = next
    swaps = jobs.compactMap { job in
      let has = self.button(for: job)
      return present(old.button(for: job)).flatMap { $0 == has ? nil : Swap(button: $0, had: job, nowOn: has) }
    }
  }

  /// Once for each controller: what A or B borrows on it.
  private func tellBorrowed() {
    guard let id = controller?.id, id != toldPad else { return }
    toldPad = id
    let news = borrowing.map { Swap(button: nil, had: $0, nowOn: button(for: $0)) }
    if !news.isEmpty { swaps = news }
  }

  public static func title(_ job: ControllerMap.Job) -> String {
    switch job {
    case .key(let key): KeySet.names.first { $0.key == key }?.name.capitalized ?? ""
    case .action(.fast): "Fast"
    case .action(.loadVersion): "Load version"
    case .action(.tray): "Tray"
    }
  }

  /// The button's own name.
  public func name(_ button: PadButton) -> String { controller?.names[button] ?? button.rawValue.capitalized }

  public func words(for swap: Swap) -> String {
    let had = Self.title(swap.had)
    let now = swap.nowOn.map { "is now on \(name($0))" } ?? "has no button now"
    guard let button = swap.button else { return "\(had) had no button on this controller, so \(had) \(now)." }
    return "\(name(button)) was \(had). \(had) \(now)."
  }

  /// What VoiceOver says of the wait, how it ended and which jobs moved.
  public var sayings: [String] {
    if let waiting { return ["Press a button for \(Self.title(waiting))."] }
    return (ending.map { [$0] } ?? []) + swaps.map(words)
  }

  // MARK: By controller

  /// Every state of the controller, also while closed, so a button held since before is no new press.
  /// `canOpen` says the game was paused before this one.
  public func read(_ pad: PadState?, canOpen: Bool) {
    let pressed = pad?.pressed ?? []
    let newButtons = pressed.subtracting(buttons)
    buttons = pressed
    if changedPad != controller?.id {
      cancel()
      (swaps, changedPad) = ([], controller?.id)
      if isOpen { tellBorrowed() }
    }
    let map = map
    stickPush = pad.flatMap { push(of: $0.stick, zone: map.deadZone) }
    // The stick only moves. A job goes by a button.
    var ways = pressed.intersection(Self.ways)
    if let stickPush { ways.insert(stickPush) }
    let newWays = ways.subtracting(held)
    held = ways
    if !newWays.isEmpty || !newButtons.isEmpty { isNewsInView = false }
    if let repeating, !held.contains(repeating.push) { stopRepeating() }

    func isNew(_ job: ControllerMap.Job) -> Bool { map.button(for: job).map(newButtons.contains) ?? false }
    guard isOpen else {
      if canOpen, isNew(.action(.tray)) { open() }
      return
    }
    if let job = waiting {
      // Whatever it is, the press is the job's and nothing else.
      if let button = PadButton.allCases.first(where: newButtons.contains) { take(button, for: job) }
      return
    }
    if isNew(.key(.b)) { return close() }
    if isNew(.key(.a)) { return press() }
    if let push = [PadButton.up, .down, .left, .right].first(where: newWays.contains) {
      step(push)
      goOn(push)
    }
  }

  private func take(_ button: PadButton, for job: ControllerMap.Job) {
    cancel()
    change([(button, job)], tellsOf: Self.jobs.filter { $0 != job })
    ending = "\(Self.title(job)) is now on \(name(button))."
    letGo()
  }

  /// The way the stick leans most. It must come well back before it can push again.
  private func push(of stick: SIMD2<Float>, zone: Float) -> PadButton? {
    var isAcross = abs(stick.x) > abs(stick.y)
    // Near a diagonal it keeps its way until the other is clearly stronger.
    if let stickPush {
      let bias: Float = stickPush == .left || stickPush == .right ? 1.5 : 1 / 1.5
      isAcross = abs(stick.x) * bias > abs(stick.y)
    }
    let way: PadButton = isAcross ? (stick.x > 0 ? .right : .left) : (stick.y > 0 ? .up : .down)
    let reach = abs(isAcross ? stick.x : stick.y)
    return reach > zone || way == stickPush && reach > zone / 2 ? way : nil
  }

  private func press() {
    switch focus {
    case .done: close()
    case .haptics: controls.settings.haptics.toggle()
    case .xbox: isXboxOrder.toggle()
    case .button(let job): choose(job)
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
      if focus == .xbox { isXboxOrder = push == .right }
    }
  }

  /// A push that stays steps again, after a moment and then steadily.
  private func goOn(_ push: PadButton) {
    stopRepeating()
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
