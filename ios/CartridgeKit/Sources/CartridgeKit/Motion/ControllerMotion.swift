import Foundation

/// The controller at one instant, for the renderer.
public struct ControllerPose: Equatable, Sendable {
  /// A press or release, as the light it sends towards the cartridge.
  public struct Pulse: Equatable, Sendable {
    /// Seconds since it happened.
    public var age: Float
    /// Brightness left over when the key was let go.
    public var from: Float
    public var pressed: Bool
  }

  /// The ten keys in the order of their bits, then the round key. 1 is fully down, and fully lit.
  public var sink, glow: [Float]
  /// Up to five for each of the ten keys, newest first.
  public var pulses: [[Pulse]]
  public var lift, pitch, yaw, dockDip: Float
  /// 0 once a real controller has taken over, 1 when the keys are all the way up.
  public var present: Float
  /// 1 when the cartridge stands out of its dock, 2 when it is seated.
  public var seat: Float
}

/// Everything that moves on the controller, from `src/emulator/controller/motion.ts` without the agent's side.
/// A controller attaching and the cartridge in the hand are the iPhone's own.
public struct ControllerMotion: Sendable {
  public static let pulsesPerKey = 5
  /// Seconds for the light to run the longest trace and fade.
  private static let lightLasts = 4.2 / 6.5 + 0.5
  /// Past this share of the way in, the cartridge goes in by itself.
  private static let catches = 0.6
  private static let raised = 0.34
  private static let tipped = -0.2

  /// How each key tips the body: where it sits, right and up from the middle of its part of the controller.
  private static let leans: [(KeySet, x: Double, y: Double)] = [
    (.a, 0.845, -0.02), (.b, 0.495, -0.15), (.select, -0.13, -0.085), (.start, 0.13, -0.085),
    (.right, 0.5, 0), (.left, -0.5, 0), (.up, 0, 0.235), (.down, 0, -0.235), (.r, 0.735, 0.392), (.l, -0.735, 0.392),
  ]

  private struct Press: Sendable {
    let at: Double
    let isDown: Bool
    let from: Double

    /// The shader works this out again along the trace.
    func brightness(at now: Double) -> Double {
      let age = now - at
      if !isDown { return from * exp(-age / 0.055) }
      return 0.34 + 0.66 * exp(-age / 0.1) * min(max(age / 0.02, 0), 1)
    }
  }

  private var time = 0.0
  private var held: KeySet = []
  private var isAttached = false
  private var isInHand = false
  /// Something changed since the last picture.
  private var isStale = true

  private var sink = [Axis](repeating: Axis(0, .press), count: 11)
  private var glow = [Double](repeating: 0, count: 11)
  private var presses = [[Press]](repeating: [], count: 10)
  private var lift = Axis(0, .land), pitch = Axis(0, .land), yaw = Axis(0, .land), dock = Axis(0, .land)
  private var present = Axis(1, .settle)
  private var seat = Axis(2, .land)
  private var controllerMustLand = false, cartridgeMustLand = false

  /// Starts at rest, with the cartridge seated.
  public init() {}

  public mutating func hold(_ keys: KeySet, roundKey: Bool = false) {
    for (index, (_, key)) in KeySet.names.enumerated() where keys.contains(key) != held.contains(key) {
      let isDown = keys.contains(key)
      let left = presses[index].first?.brightness(at: time) ?? 0
      presses[index].insert(Press(at: time, isDown: isDown, from: left), at: 0)
      presses[index] = Array(presses[index].prefix(Self.pulsesPerKey))
      sink[index].target = isDown ? 1 : 0
      isStale = true
    }
    held = keys
    if sink[10].target != (roundKey ? 1 : 0) { isStale = true }
    sink[10].target = roundKey ? 1 : 0
  }

  /// A real controller has arrived or gone.
  public mutating func setAttached(_ isAttached: Bool) {
    self.isAttached = isAttached
    present.target = isAttached ? 0 : 1
    isStale = true
  }

  /// Follows the finger: 0 is standing out of the dock, 1 is all the way in.
  public mutating func dragCartridge(to depth: Double) {
    isInHand = true
    seat.place(1 + min(max(depth, 0), 1))
    seat.target = seat.value
    if depth < 0.88 { cartridgeMustLand = true }
    isStale = true
  }

  /// Let go: past 60% of the way in it seats and this is true. Otherwise it goes back out.
  public mutating func dropCartridge() -> Bool {
    let isSeated = seat.value - 1 > Self.catches
    isInHand = false
    seat.target = isSeated ? 2 : 1
    isStale = true
    return isSeated
  }

  /// Puts the cartridge in without a hand.
  public mutating func seatCartridge() {
    if seat.value < 1.88 { cartridgeMustLand = true }
    isInHand = false
    seat.target = 2
    isStale = true
  }

  /// Moves everything on by `dt` seconds. False when nothing is left to draw.
  public mutating func advance(_ dt: Double, reduced: Bool) -> Bool {
    time += dt
    if reduced { return finish() }
    steer()
    // Asked before moving, so the picture at the very end is still drawn.
    let isMoving = isStale || isInHand || axes.contains { self[keyPath: $0].isMoving } || sink.contains(where: \.isMoving)
    isStale = false
    for axis in axes { self[keyPath: axis].step(dt, reduced: false) }
    for index in sink.indices { sink[index].step(dt, reduced: false) }
    land()
    let isFading = fadeGlow(dt)
    let lastPress = presses.compactMap(\.first?.at).max() ?? -.infinity
    return isMoving || isFading || time - lastPress < Self.lightLasts
  }

  public var pose: ControllerPose {
    ControllerPose(
      sink: sink.map { Float(min(1.25, $0.value)) },
      glow: glow.map(Float.init),
      pulses: presses.map { row in
        row.map { .init(age: Float(time - $0.at), from: Float($0.from), pressed: $0.isDown) }
      },
      lift: Float(max(-0.012, lift.value)), pitch: Float(pitch.value), yaw: Float(yaw.value),
      dockDip: Float(dock.value), present: Float(min(max(present.value, 0), 1)), seat: Float(max(1, seat.value)))
  }

  private var axes: [WritableKeyPath<Self, Axis>] { [\.lift, \.pitch, \.yaw, \.dock, \.present, \.seat] }

  private mutating func steer() {
    // Coming back, the controller rises into place and then lands.
    let isRising = !isAttached && present.value < 0.84
    var (x, y) = (0.0, 0.0)
    for (key, keyX, keyY) in Self.leans where held.contains(key) { (x, y) = (x + keyX, y + keyY) }
    lift.target = isRising ? Self.raised : 0
    pitch.target = (isRising ? Self.tipped : 0) - min(max(y, -0.5), 0.5) * 0.03
    yaw.target = min(max(x, -1.1), 1.1) * 0.021
  }

  /// What comes down hard enough bounces a little and pushes the dock, once.
  private mutating func land() {
    if lift.value > 0.12 { controllerMustLand = true }
    if controllerMustLand && lift.target == 0 && lift.value < 0.012 {
      controllerMustLand = false
      let impact = min(3.2, abs(lift.velocity))
      lift.place(0.012, velocity: impact * 0.2)
      dock.kick(impact * 0.62)
    }
    if cartridgeMustLand && !isInHand && seat.target == 2 && seat.value > 1.988 {
      cartridgeMustLand = false
      let impact = min(3.2, abs(seat.velocity))
      seat.place(1.988, velocity: -impact * 0.2)
      dock.kick(impact * 0.62)
    }
  }

  private mutating func fadeGlow(_ dt: Double) -> Bool {
    var isFading = false
    for index in glow.indices {
      let goal = goalGlow(index)
      let gap = goal - glow[index]
      if abs(gap) <= 0.002 {
        glow[index] = goal
      } else {
        glow[index] += gap * (1 - exp(-dt / (gap > 0 ? 0.022 : 0.075)))
        isFading = true
      }
    }
    return isFading
  }

  private func goalGlow(_ index: Int) -> Double {
    index == 10 ? min(max(sink[10].value, 0), 1) * 0.8 : held.contains(KeySet.names[index].key) ? 1 : 0
  }

  /// Less motion keeps the meaning and drops the journey. Only a finger still moves the cartridge.
  private mutating func finish() -> Bool {
    (lift.target, pitch.target, yaw.target, dock.target) = (0, 0, 0, 0)
    (controllerMustLand, cartridgeMustLand, isStale) = (false, false, false)
    for axis in axes { self[keyPath: axis].step(1, reduced: true) }
    for index in sink.indices { sink[index].step(1, reduced: true) }
    for index in glow.indices { glow[index] = goalGlow(index) }
    return false
  }
}
