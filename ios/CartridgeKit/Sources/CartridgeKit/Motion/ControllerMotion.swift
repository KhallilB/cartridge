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
  /// 0 when the keys are up and -0.33 when they are down in the table. Coming up, they pass 0 a little.
  public var lift: Float
  public var pitch, yaw, dockDip: Float
  /// How much of the controller shows: 0 beside a real one, 1 without.
  public var present: Float
  /// 1 when the cartridge stands out of its dock, 2 when it is seated. It passes each a little as it arrives.
  public var seat: Float
  /// How much of the dock shows, with the cartridge in it.
  public var dockShown: Float
  /// How far the round key has come up by itself beside a real controller, 0 to 1. It passes 1 a little.
  public var roundKeyUp: Float
}

/// Everything that moves on the controller, from `src/emulator/controller/motion.ts` without the agent's side.
/// A controller attaching and the cartridge in the hand are the iPhone's own.
public struct ControllerMotion: Sendable {
  public static let pulsesPerKey = 5
  /// Past this share of the way in, the cartridge goes in by itself.
  private static let catches = 0.6
  /// How deep the keys go into the table.
  private static let sunk = -0.33

  /// How far each arrow leans the body its own way. By its place, left of the middle, Right would lean left.
  private static let arrowLeans: [KeySet: SIMD2<Double>] = [
    .right: [0.5, 0], .left: [-0.5, 0], .up: [0, 0.235], .down: [0, -0.235],
  ]
  /// Half the desktop's body, which its lean was made for.
  private static let desktopHalf = SIMD2(1.2, 0.62)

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
  private var isInHand = false
  /// The keys are all the way down, so the game and the dock are in their other places.
  public private(set) var areKeysDown = false
  /// Something changed since the last picture.
  private var isStale = true

  private var sink = [Axis](repeating: Axis(0, .press), count: 11)
  private var glow = [Double](repeating: 0, count: 11)
  private var presses = [[Press]](repeating: [], count: 10)
  private var pitch = Axis(0, .land), yaw = Axis(0, .land), dock = Axis(0, .land)
  private var keysUp = Axis(1, .land), present = Axis(1, .settle), dockShown = Axis(1, .settle)
  private var roundKeyUp = Axis(0, .land)
  private var isAttached = false, isDockWanted = false
  private var seat = Axis(2, .land)
  /// Where the cartridge goes when nobody holds it: 1 is out, 2 is in.
  private var restsAt = 2.0
  private var mustKnock = false

  /// The controller as it is drawn now. Turning the phone gives a new one.
  public var scene: ControllerScene { didSet { if scene != oldValue { isStale = true } } }

  /// Starts at rest, with the cartridge seated.
  public init(scene: ControllerScene) {
    self.scene = scene
  }

  public mutating func hold(_ keys: KeySet, roundKey: Bool) {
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
    _ = aim()
    isStale = true
  }

  /// Beside a real controller, the dock and the round key are away until this.
  public mutating func showDock(_ isShown: Bool) {
    if isShown == isDockWanted { return }
    isDockWanted = isShown
    _ = aim()
    isStale = true
  }

  /// Follows the finger: 0 is standing out of the dock, 1 is all the way in.
  public mutating func dragCartridge(to depth: Double) {
    isInHand = true
    mustKnock = false
    seat.place(1 + min(max(depth, 0), 1))
    seat.target = seat.value
    isStale = true
  }

  /// Let go: past 60% of the way in it seats and this is true. Otherwise it goes back out.
  /// With nothing in the hand it only says where the cartridge is.
  public mutating func dropCartridge() -> Bool {
    guard isInHand else { return restsAt == 2 }
    let isSeated = seat.value - 1 > Self.catches
    letGo(to: isSeated ? 2 : 1)
    return isSeated
  }

  /// A call, or leaving the app, ends a pull without a choice: the cartridge goes back where it was.
  public mutating func cancelDrag() {
    if isInHand { letGo(to: restsAt) }
  }

  /// A tap presses in a cartridge that is out, and this is true. One that is in only nudges its dock.
  public mutating func tapCartridge() -> Bool {
    if restsAt == 1 {
      seatCartridge()
      return true
    }
    dock.kick(0.8)
    isStale = true
    return false
  }

  /// Puts the cartridge in without a hand.
  public mutating func seatCartridge() {
    letGo(to: 2)
  }

  private mutating func letGo(to place: Double) {
    isInHand = false
    restsAt = place
    seat.target = place
    // Too close to home, it only slides in.
    mustKnock = place == 2 && (mustKnock || seat.value < 1.85)
    isStale = true
  }

  /// Moves everything on by `dt` seconds. False when nothing is left to draw.
  /// `reduced` keeps the meaning and drops the journey: one step reaches the end, and only the next is false.
  public mutating func advance(_ dt: Double, reduced: Bool) -> Bool {
    let dt = min(max(dt, 0), SpringState.longestStep)
    time += dt
    steer()
    // Asked before moving, so the picture at the very end is still drawn.
    let isMoving = isStale || axes.contains { self[keyPath: $0].isMoving } || sink.contains(where: \.isMoving)
    isStale = false
    repeat {
      for axis in axes { self[keyPath: axis].step(dt, reduced: reduced) }
      for index in sink.indices { sink[index].step(dt, reduced: reduced) }
    } while aim() && reduced
    if mustKnock && seat.value >= 1.98 {
      mustKnock = false
      if !reduced { dock.kick(1.5) }
    }
    let isFading = fadeGlow(dt, reduced: reduced)
    let lastPress = presses.compactMap(\.first?.at).max() ?? -.infinity
    return isMoving || isFading || !reduced && time - lastPress < lightLasts
  }

  /// The dock is gone before it jumps, and the keys wait for that. True when something has a new place to go to.
  private mutating func aim() -> Bool {
    // Its last few percent can't be seen.
    let areUp = !isAttached && !(areKeysDown && dockShown.value > 0.08)
    let areDown = !areUp && Self.lift(keysUp.value) <= Double(ControllerScene.hiddenLift)
    if areDown != areKeysDown {
      areKeysDown = areDown
      dockShown.place(0)
      roundKeyUp.place(0)
    }
    let isWanted = isAttached && areDown && isDockWanted
    let before = [keysUp.target, dockShown.target, roundKeyUp.target]
    keysUp.move(to: areUp ? 1 : 0, on: areUp ? .land : .settle)
    present.target = keysUp.target
    dockShown.target = areUp || isWanted ? 1 : 0
    roundKeyUp.move(to: isWanted ? 1 : 0, on: isWanted ? .land : .settle)
    return before != [keysUp.target, dockShown.target, roundKeyUp.target]
  }

  private static func lift(_ keysUp: Double) -> Double { sunk * (1 - keysUp) }

  public var pose: ControllerPose {
    // Flat on the table, the body can't lean.
    let up = min(max(keysUp.value, 0), 1)
    return ControllerPose(
      sink: sink.map { Float(min(1.25, $0.value)) },
      glow: glow.map(Float.init),
      pulses: presses.map { row in
        row.map { .init(age: Float(time - $0.at), from: Float($0.from), pressed: $0.isDown) }
      },
      lift: Float(Self.lift(keysUp.value)), pitch: Float(pitch.value * up), yaw: Float(yaw.value * up),
      dockDip: Float(dock.value), present: Float(min(max(present.value, 0), 1)), seat: Float(seat.value),
      dockShown: Float(min(max(dockShown.value, 0), 1)), roundKeyUp: Float(max(roundKeyUp.value, 0)))
  }

  private var axes: [WritableKeyPath<Self, Axis>] {
    [\.pitch, \.yaw, \.dock, \.keysUp, \.present, \.seat, \.dockShown, \.roundKeyUp]
  }

  /// Seconds for the light to run the longest trace and fade to 3%, which nobody can see.
  private var lightLasts: Double { Double(scene.longestTrace) / 6.5 + 0.3 }

  /// Towards the keys that are held, so that the body's edge moves as far as the desktop's.
  private mutating func steer() {
    let size = Self.desktopHalf / SIMD2(scene.bodyHalf)
    var lean = SIMD2(0.0, 0.0)
    for key in scene.keys.prefix(10) where held.contains(key.key) {
      lean += Self.arrowLeans[key.key] ?? SIMD2(key.centre - scene.bodyCentre) * size
    }
    pitch.target = -min(max(lean.y, -0.5), 0.5) * 0.03 * size.y
    yaw.target = min(max(lean.x, -1.1), 1.1) * 0.021 * size.x
  }

  private mutating func fadeGlow(_ dt: Double, reduced: Bool) -> Bool {
    var isFading = false
    for index in glow.indices {
      let goal = goalGlow(index)
      let gap = goal - glow[index]
      if abs(gap) <= 0.002 {
        glow[index] = goal
      } else {
        glow[index] += reduced ? gap : gap * (1 - exp(-dt / (gap > 0 ? 0.022 : 0.075)))
        isFading = true
      }
    }
    return isFading
  }

  private func goalGlow(_ index: Int) -> Double {
    index == 10 ? min(max(sink[10].value, 0), 1) * 0.8 : held.contains(KeySet.names[index].key) ? 1 : 0
  }
}
