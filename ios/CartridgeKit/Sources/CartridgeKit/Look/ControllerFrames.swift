import CoreGraphics

/// Decides what to draw of the controller at each refresh, and when nothing is left to draw.
public struct ControllerFrames: Sendable {
  /// What the app shows now.
  public struct Stage: Equatable, Sendable {
    public var layout: ControllerLayout
    public var size: CGSize
    /// Pixels a point.
    public var ratio: CGFloat
    public var scheme: Scheme
    public var isAttached, isCalm: Bool
    /// Beside a real controller, the dock and the round key show too.
    public var isDockShown = false
    /// The picture in the cartridge's window.
    public var window: WindowPicture?

    public init(
      layout: ControllerLayout, size: CGSize, ratio: CGFloat, scheme: Scheme, isAttached: Bool, isCalm: Bool,
      window: WindowPicture? = nil
    ) {
      (self.layout, self.size, self.ratio) = (layout, size, ratio)
      (self.scheme, self.isAttached, self.isCalm, self.window) = (scheme, isAttached, isCalm, window)
    }

    public var pixels: CGSize { CGSize(width: (size.width * ratio).rounded(), height: (size.height * ratio).rounded()) }
  }

  /// How long one piece of work should keep the graphics chip, in seconds, because the game needs it too.
  /// Only a frame at rest is cut to fit. A moving one gets smaller, so on a very slow phone it takes longer.
  private static let wantedWork = 0.006
  /// The most refreshes spent drawing at rest, however slow the phone.
  private static let restingRefreshes = 24
  /// Failures in a row before it stops trying.
  private static let failuresAllowed = 3
  /// Pixels a point while something moves. A slow phone goes down this list until it comes to rest.
  private static let sharpness: [CGFloat] = [1.5, 1.05, 0.75]

  public private(set) var stage: Stage
  /// The keys are in the table, so the game can have the room.
  public private(set) var areKeysDown: Bool
  /// The screen shows the finished controller. Until then the flat one is needed.
  public private(set) var isReady = false
  private var motion: ControllerMotion
  private var input = InputMixer()
  /// Pressed since the last frame, even if already let go.
  private var unseen: KeySet = []
  private var isRoundKeyHeld = false
  private var lastTime: Double?
  /// The picture on the screen is of something else.
  private var isStale = true
  private var wasMoving = false
  private var rest = Rest()
  private var failures = 0
  /// Seconds the graphics chip needs for a whole frame at full size.
  private var cost = 0.0
  private var sharpnessStep = 0

  /// The next frame at rest, how far its strips have come and how many refreshes went into it and those before.
  private struct Rest {
    var (count, strip, strips, refreshes) = (1, 0, 1, 0)
    var scale: CGFloat = 1
  }

  public init(_ stage: Stage) {
    self.stage = stage
    areKeysDown = stage.isAttached
    motion = ControllerMotion(scene: stage.layout.scene)
    motion.setAttached(stage.isAttached)
    motion.showDock(stage.isDockShown)
    // With a controller here from the start, nobody sees the keys go down.
    _ = motion.advance(0, reduced: true)
  }

  public mutating func show(_ stage: Stage) {
    guard stage != self.stage else { return }
    tryAgain()
    if (stage.isAttached, stage.isDockShown) != (self.stage.isAttached, self.stage.isDockShown) {
      motion.setAttached(stage.isAttached)
      motion.showDock(stage.isDockShown)
      // Behind the flat one, nobody sees the keys go down.
      if !isReady { _ = motion.advance(0, reduced: true) }
    }
    var before = self.stage
    (before.isAttached, before.isDockShown) = (stage.isAttached, stage.isDockShown)
    if stage != before { isStale = true }
    motion.scene = stage.layout.scene
    self.stage = stage
  }

  public mutating func hold(_ input: InputMixer, roundKey: Bool, at time: Double) {
    let before = (self.input.keys(at: time), isRoundKeyHeld)
    (self.input, isRoundKeyHeld) = (input, roundKey)
    let held = self.input.keys(at: time)
    if before != (held, roundKey) { tryAgain() }
    unseen.formUnion(held)
  }

  public mutating func move(_ move: CartridgeMove) {
    motion.move(move)
    tryAgain()
  }

  /// The one that is drawn.
  public var cartridge: CartridgeSeat {
    get { motion.cartridge }
    set { (motion.cartridge, isStale) = (newValue, true) }
  }

  /// The screen may have lost its picture.
  public mutating func drawAgain() {
    isStale = true
    tryAgain()
  }

  /// The flat one is shown over it, for now.
  public mutating func cover() { (isReady, isStale) = (false, true) }

  private mutating func tryAgain() {
    if failures == Self.failuresAllowed { failures = 0 }
  }

  /// A step didn't reach the screen. Nothing says how much of it did, so the next one starts afresh.
  public mutating func failed() {
    (isStale, failures) = (true, min(failures + 1, Self.failuresAllowed))
    if failures == Self.failuresAllowed { isReady = false }
  }

  /// A step reached the screen. `seconds` is how long the graphics chip worked on it.
  public mutating func took(_ seconds: Double, for step: ControllerRenderer.Step) {
    failures = 0
    if !isStale { isReady = true }
    let whole =
      switch step {
      case .fresh(let scale), .moving(let scale): seconds / (scale * scale)
      case .resting(_, let scale, _, let strips): seconds * Double(strips) / (scale * scale)
      }
    cost = cost == 0 ? whole : cost * 0.8 + whole * 0.2
    keepWorkShort()
  }

  private mutating func keepWorkShort() {
    let last = Self.sharpness.count - 1
    while sharpnessStep < last, cost * scale * scale > Self.wantedWork { sharpnessStep += 1 }
  }

  private var scale: CGFloat { min(0.75, Self.sharpness[sharpnessStep] / stage.ratio) }

  /// Nil when nothing is left to draw, or drawing keeps failing. Ask again after any change.
  public mutating func next(at time: Double) -> (picture: ControllerRenderer.Picture, step: ControllerRenderer.Step)? {
    guard failures < Self.failuresAllowed else {
      lastTime = nil
      return nil
    }
    motion.hold(
      stage.isAttached ? [] : input.keys(at: time).union(unseen),
      roundKey: isRoundKeyHeld && (stage.isDockShown || !stage.isAttached))
    unseen = []
    // This goes on for longer than the shortest tap, so the tap's end is always seen.
    let isMoving = motion.advance(time - (lastTime ?? time - 1.0 / 60), reduced: stage.isCalm)
    lastTime = time

    let pose = motion.pose
    // The game jumps to its new place, and so must its shadow.
    if motion.areKeysDown != areKeysDown { (areKeysDown, isStale) = (motion.areKeysDown, true) }

    // With Reduce Motion the last change was mixed with the picture before it.
    let step: ControllerRenderer.Step
    if isStale || stage.isCalm && wasMoving && !isMoving {
      step = .fresh(scale: scale)
      rest = Rest()
    } else if isMoving {
      if !wasMoving {
        sharpnessStep = 0
        keepWorkShort()
      }
      step = .moving(scale: scale)
      rest = Rest()
    } else {
      guard let next = nextAtRest() else {
        lastTime = nil
        return nil
      }
      step = next
    }
    (isStale, wasMoving) = (false, isMoving)
    return (picture(pose), step)
  }

  /// Mixes as many frames as there is time for. Two always fit, if need be at a lower size.
  private mutating func nextAtRest() -> ControllerRenderer.Step? {
    if rest.strip == 0 {
      let most = Self.restingRefreshes / 2
      rest.strips = min(most, max(1, Int((cost / Self.wantedWork).rounded(.up))))
      rest.scale = min(1, (Double(most) * Self.wantedWork / cost).squareRoot())
      guard rest.count <= ControllerRenderer.restingFrames, rest.refreshes + rest.strips <= Self.restingRefreshes else {
        // A frame that turns out quicker must not start it again.
        rest.count = .max
        return nil
      }
    }
    let step = ControllerRenderer.Step.resting(rest.count, scale: rest.scale, strip: rest.strip, of: rest.strips)
    (rest.strip, rest.refreshes) = (rest.strip + 1, rest.refreshes + 1)
    if rest.strip == rest.strips { (rest.count, rest.strip) = (rest.count + 1, 0) }
    return step
  }

  private func picture(_ pose: ControllerPose) -> ControllerRenderer.Picture {
    let game = areKeysDown ? stage.layout.attachedGameFrame : stage.layout.gameFrame
    var hole = GameRenderer.pixels(in: game, scale: stage.ratio)
      .applying(CGAffineTransform(scaleX: 1 / stage.ratio, y: 1 / stage.ratio))
    if !stage.layout.isSideways && !areKeysDown {
      hole = CGRect(x: hole.minX, y: 0, width: hole.width, height: hole.maxY)
    }
    var picture = ControllerRenderer.Picture(
      layout: stage.layout, size: stage.size, hole: hole, pose: pose, scheme: stage.scheme, isCalm: stage.isCalm)
    picture.dock = Self.dock(pose, in: stage, isMoved: areKeysDown)
    return picture
  }

  static func dock(_ pose: ControllerPose, in stage: Stage, isMoved: Bool) -> DockRenderer.Picture {
    let layout = stage.layout
    let unit = layout.sceneFrame.width / CGFloat(2 * layout.scene.halfWidth)
    return .init(
      frame: isMoved ? layout.attachedDockFrame : layout.dockFrame, seat: pose.seat, dip: CGFloat(pose.dockDip) * unit,
      fade: pose.dockShown, scheme: stage.scheme, window: stage.window)
  }
}
