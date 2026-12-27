import CartridgeKit
import SwiftUI
import Synchronization

extension EnvironmentValues {
  /// Reduce Motion is on: everything goes straight to its end.
  var isCalm: Bool {
    #if DEBUG
      if CommandLine.arguments.contains("-less-motion") { return true }
    #endif
    return accessibilityReduceMotion
  }
}

/// Puts the finished controller on the screen from a thread of its own, so the game never waits for it.
/// Its thread keeps it alive until `stop`.
nonisolated final class ControllerPicture: NSObject, CAMetalDisplayLinkDelegate, @unchecked Sendable {
  let layer = CAMetalLayer()
  private let renderer: ControllerRenderer
  private let frames: Mutex<ControllerFrames>
  private let loop = Mutex<CFRunLoop?>(nil)
  /// False behind the flat one and while the app is away: iOS doesn't let an app draw once it has left.
  private let isShown = Atomic(false)
  /// One frame at a time, so a slow phone draws fewer instead of falling behind.
  private let isDrawing = Atomic(false)
  private let isOver = Atomic(false)
  /// Frames that reached the screen, for the tests.
  let drawn = Atomic(0)
  /// Called when `isReady` or `areKeysDown` changes, and when the cartridge comes home.
  @MainActor var onChange: () -> Void = {}

  // Only the drawing thread uses these.
  private var link: CAMetalDisplayLink?
  private var wereKeysDown = false, wasHome = true

  /// Compiling the shader takes a while, so that part leaves the main thread. The layer must be made on it.
  @MainActor static func make(_ stage: ControllerFrames.Stage) async throws -> ControllerPicture {
    #if DEBUG
      if CommandLine.arguments.contains("-cannot-draw") { throw GameCoreError.noMemory }
    #endif
    guard let device = MTLCreateSystemDefaultDevice() else { throw GameCoreError.noMemory }
    return ControllerPicture(device: device, renderer: try await renderer(for: device), stage: stage)
  }

  @concurrent private static func renderer(for device: any MTLDevice) async throws -> sending ControllerRenderer {
    #if DEBUG || METER
      let start = CACurrentMediaTime()
      defer { Meter.shared?.count { $0.compiled("controller", CACurrentMediaTime() - start) } }
    #endif
    return try ControllerRenderer(device: device)
  }

  @MainActor private init(
    device: any MTLDevice, renderer: sending ControllerRenderer, stage: ControllerFrames.Stage
  ) {
    self.renderer = renderer
    frames = Mutex(ControllerFrames(stage))
    super.init()
    layer.device = device
    layer.pixelFormat = ControllerRenderer.pixelFormat
    layer.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
    layer.isOpaque = true
    place(stage)
  }

  func start() {
    let thread = Thread { [self] in
      let link = CAMetalDisplayLink(metalLayer: layer)
      link.delegate = self
      link.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: 60, preferred: 60)
      link.add(to: .current, forMode: .common)
      self.link = link
      let isStopped = loop.withLock { loop in
        loop = isOver.load(ordering: .relaxed) ? nil : CFRunLoopGetCurrent()
        return loop == nil
      }
      if !isStopped { CFRunLoopRun() }
      link.invalidate()
    }
    thread.name = "Controller"
    thread.qualityOfService = .userInitiated
    thread.start()
  }

  /// Ends the thread, and with it everything here.
  func stop() {
    loop.withLock { _ in isOver.store(true, ordering: .relaxed) }
    onThread { _ in CFRunLoopStop(CFRunLoopGetCurrent()) }
  }

  var isReady: Bool { frames.withLock { $0.isReady } }
  var areKeysDown: Bool { frames.withLock { $0.areKeysDown } }
  var cartridge: CartridgeSeat { frames.withLock { $0.cartridge } }

  @MainActor func show(_ stage: ControllerFrames.Stage) {
    place(stage)
    change { $0.show(stage) }
  }

  @MainActor private func place(_ stage: ControllerFrames.Stage) {
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    layer.contentsScale = stage.ratio
    layer.frame = CGRect(origin: .zero, size: stage.size)
    layer.drawableSize = stage.pixels
    CATransaction.commit()
  }

  func setShown(_ isShown: Bool) {
    guard self.isShown.exchange(isShown, ordering: .relaxed) != isShown else { return }
    // The screen has an old picture, or none.
    if isShown { change { $0.drawAgain() } }
  }

  func change(_ change: (inout ControllerFrames) -> Void) {
    frames.withLock { change(&$0) }
    onThread { $0.link?.isPaused = false }
  }

  func move(_ move: CartridgeMove) {
    change { $0.move(move) }
    // It may be home again before the next picture, and that must be told too.
    onThread { $0.wasHome = false }
  }

  private func onThread(_ work: @escaping @Sendable (ControllerPicture) -> Void) {
    loop.withLock { loop in
      guard let loop else { return }
      CFRunLoopPerformBlock(loop, CFRunLoopMode.commonModes.rawValue) { [self] in work(self) }
      CFRunLoopWakeUp(loop)
    }
  }

  func metalDisplayLink(_ link: CAMetalDisplayLink, needsUpdate update: CAMetalDisplayLink.Update) {
    // This thread has no pool of its own, and the drawables must be given back.
    autoreleasepool { refresh(link, update) }
  }

  private func refresh(_ link: CAMetalDisplayLink, _ update: CAMetalDisplayLink.Update) {
    guard isShown.load(ordering: .relaxed) else { return link.isPaused = true }
    guard !isDrawing.load(ordering: .acquiring) else { return }
    let texture = update.drawable.texture
    let (fits, ratio, next, areKeysDown, isHome) = frames.withLock { frames in
      // After a turn of the phone, a drawable of the old size can still come.
      let fits = texture.width == Int(frames.stage.pixels.width)
      let next = fits ? frames.next(at: update.targetTimestamp) : nil
      return (fits, frames.stage.ratio, next, frames.areKeysDown, frames.cartridge.isHome)
    }
    guard fits else { return }
    if areKeysDown != wereKeysDown || isHome && !wasHome { tell() }
    (wereKeysDown, wasHome) = (areKeysDown, isHome)
    guard let (picture, step) = next else { return link.isPaused = true }
    guard let commands = renderer.draw(picture, step, ratio: ratio, on: texture) else {
      return finish(step, seconds: nil)
    }
    isDrawing.store(true, ordering: .relaxed)
    #if DEBUG || METER
      if let meter = Meter.shared {
        let handed = CACurrentMediaTime()
        commands.addCompletedHandler { done in
          if done.error == nil { meter.count { $0.controller(step, at: handed, seconds: done.gpuEndTime - done.gpuStartTime) } }
        }
      }
    #endif
    commands.addCompletedHandler { [self] done in
      finish(step, seconds: done.error == nil ? done.gpuEndTime - done.gpuStartTime : nil)
      isDrawing.store(false, ordering: .releasing)
    }
    commands.present(update.drawable)
    commands.commit()
  }

  /// `seconds` is nil when the graphics chip couldn't do it.
  private func finish(_ step: ControllerRenderer.Step, seconds: Double?) {
    let hasChanged = frames.withLock { frames in
      let wasReady = frames.isReady
      if let seconds { frames.took(seconds, for: step) } else { frames.failed() }
      return frames.isReady != wasReady
    }
    if seconds != nil { drawn.add(1, ordering: .relaxed) }
    if hasChanged { tell() }
  }

  private func tell() { DispatchQueue.main.async { self.onChange() } }
}

/// The controller behind the game. It covers the screen, and `TouchPad` lies over it.
struct ControllerView: UIViewRepresentable {
  let player: Player
  let layout: ControllerLayout
  let size: CGSize
  /// The picture in the cartridge's window.
  let window: WindowPicture?
  let isAttached, isDockShown: Bool
  /// The keys are all the way down, or no longer are.
  @Binding var areKeysDown: Bool

  func makeUIView(context: Context) -> ControllerBackdrop {
    ControllerBackdrop(player: player, stage: stage(context)) { areKeysDown = $0 }
  }

  func updateUIView(_ view: ControllerBackdrop, context: Context) {
    view.show(stage(context), isPlain: context.environment.colorSchemeContrast == .increased)
  }

  private func stage(_ context: Context) -> ControllerFrames.Stage {
    var stage = ControllerFrames.Stage(
      layout: layout, size: size, ratio: context.environment.displayScale, scheme: Scheme.all[0], isAttached: isAttached,
      isCalm: context.environment.isCalm, window: window)
    stage.isDockShown = isDockShown
    return stage
  }
}

final class ControllerBackdrop: UIView {
  private let player: Player
  private let onKeysDown: (Bool) -> Void
  private let flat: FlatControllerView
  private var stage: ControllerFrames.Stage
  private var picture: ControllerPicture?
  /// Increase Contrast.
  private var isPlain = false
  private var isAway = UIApplication.shared.applicationState == .background

  init(player: Player, stage: ControllerFrames.Stage, onKeysDown: @escaping (Bool) -> Void) {
    (self.player, self.stage, self.onKeysDown) = (player, stage, onKeysDown)
    flat = FlatControllerView(player: player, stage: stage)
    super.init(frame: .zero)
    isUserInteractionEnabled = false
    addSubview(flat)
    player.onKeys = { [weak self] in self?.light() }
    player.cartridge.onMove = { [weak self] in self?.move($0) }
    player.cartridge.liftShown = { [weak self] in self?.cartridge.lift ?? 0 }
    let centre = NotificationCenter.default
    centre.addObserver(self, selector: #selector(left), name: UIApplication.didEnterBackgroundNotification, object: nil)
    centre.addObserver(self, selector: #selector(cameBack), name: UIApplication.willEnterForegroundNotification, object: nil)
    centre.addObserver(self, selector: #selector(isActive), name: UIApplication.didBecomeActiveNotification, object: nil)
    #if DEBUG
      player.controllerReport = { [weak self] in
        guard let self else { return "" }
        let drawn = picture?.drawn.load(ordering: .relaxed) ?? 0
        return "drawn=\(drawn) calm=\(stage.isCalm ? 1 : 0) flat=\(flat.isHidden ? 0 : 1)"
      }
    #endif
    Task { await finish() }
  }

  required init?(coder: NSCoder) { nil }

  isolated deinit { picture?.stop() }

  /// Without the graphics for it, the flat one stays.
  private func finish() async {
    guard let picture = try? await ControllerPicture.make(stage) else { return }
    self.picture = picture
    picture.onChange = { [weak self] in self?.follow() }
    layer.insertSublayer(picture.layer, at: 0)
    picture.change { [seat = player.cartridge.seat] in $0.cartridge = seat }
    picture.start()
    show(stage, isPlain: isPlain)
  }

  func show(_ stage: ControllerFrames.Stage, isPlain: Bool) {
    (self.stage, self.isPlain) = (stage, isPlain)
    flat.stage = stage
    flat.frame = CGRect(origin: .zero, size: stage.size)
    picture?.show(stage)
    if isPlain { picture?.change { $0.cover() } }
    picture?.setShown(!isPlain && !isAway)
    light()
    follow()
  }

  private func move(_ move: CartridgeMove) {
    picture?.move(move)
    if !flat.isHidden { flat.setNeedsDisplay() }
    follow()
  }

  private var isFinished: Bool { !isPlain && picture?.isReady == true }
  /// The one on the screen.
  private var cartridge: CartridgeSeat { isFinished ? picture?.cartridge ?? .init() : player.cartridge.seat }

  private func light() {
    let (input, roundKey) = (player.input, player.isRoundKeyHeld)
    picture?.change { $0.hold(input, roundKey: roundKey, at: CACurrentMediaTime()) }
    if !flat.isHidden { flat.light() }
  }

  /// The flat one stays in front until the finished one is on the screen, and comes back if that can't be drawn.
  private func follow() {
    let isFinished = isFinished
    if flat.isHidden != isFinished {
      flat.isHidden = isFinished
      flat.setNeedsDisplay()
    }
    let areDown = isFinished ? picture?.areKeysDown ?? false : stage.isAttached
    // SwiftUI may be in the middle of an update.
    DispatchQueue.main.async {
      self.onKeysDown(areDown)
      if self.cartridge.isHome { self.player.cartridge.landed() }
    }
  }

  @objc private func left() {
    isAway = true
    picture?.setShown(false)
  }

  @objc private func cameBack() {
    isAway = false
    // Nobody saw it go home.
    picture?.change { [seat = player.cartridge.seat] in $0.cartridge = seat }
    picture?.setShown(!isPlain)
  }

  /// The phone can still refuse to draw as the app comes back, but not now.
  @objc private func isActive() {
    if picture?.isReady == false { picture?.change { $0.drawAgain() } }
  }
}

private final class FlatControllerView: UIView {
  private let player: Player
  var stage: ControllerFrames.Stage { didSet { if stage != oldValue { setNeedsDisplay() } } }
  private var drawn: (held: KeySet, roundKey: Bool) = ([], false)

  init(player: Player, stage: ControllerFrames.Stage) {
    (self.player, self.stage) = (player, stage)
    super.init(frame: CGRect(origin: .zero, size: stage.size))
    contentMode = .redraw
  }

  required init?(coder: NSCoder) { nil }

  override func draw(_ rect: CGRect) {
    guard let context = UIGraphicsGetCurrentContext() else { return }
    drawn = (player.heldKeys, player.isRoundKeyHeld)
    FlatController.draw(
      stage, held: drawn.held, roundKey: drawn.roundKey, seat: Float(2 - player.cartridge.seat.lift), in: context)
  }

  func light() {
    let held = player.heldKeys
    if drawn != (held, player.isRoundKeyHeld) { setNeedsDisplay() }
    NSObject.cancelPreviousPerformRequests(withTarget: self)
    // A quick tap stays down a little longer than its finger, and nothing says when it ends.
    if !held.isEmpty, !isHidden { perform(#selector(lightAgain), with: nil, afterDelay: 0.05) }
  }

  @objc private func lightAgain() { light() }
}
