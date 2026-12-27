import CartridgeKit
import SwiftUI
import Synchronization

/// Tells the game about every refresh of the screen, and puts its newest picture there. Each has a thread of its own,
/// so a drawing that waits for the graphics chip never makes the game or its sound late. It lasts as long as the app.
nonisolated final class GamePicture: NSObject, CAMetalDisplayLinkDelegate, @unchecked Sendable {
  let layer = CAMetalLayer()
  private let renderer: GameRenderer
  /// Decides for both threads when they follow the screen.
  private let watch = Mutex(ScreenWatch())
  private let threads = Mutex<[(loop: CFRunLoop, follow: @Sendable (Bool) -> Void)]>([])

  // Only the clock's thread uses this one, and only the drawing thread the next two.
  private var clock: CADisplayLink?
  private var link: CAMetalDisplayLink?
  private var drawn = (frames: -1, width: 0)
  private let session = Mutex<GameSession?>(nil)

  /// Compiling the shader takes a while, so that part leaves the main thread. The layer must be made on it.
  @MainActor static func make() async throws -> GamePicture {
    guard let device = MTLCreateSystemDefaultDevice() else { throw GameCoreError.noMemory }
    return GamePicture(device: device, renderer: try await renderer(for: device))
  }

  @concurrent private static func renderer(for device: any MTLDevice) async throws -> sending GameRenderer {
    #if DEBUG || METER
      let start = CACurrentMediaTime()
      defer { Meter.shared?.count { $0.compiled("game", CACurrentMediaTime() - start) } }
    #endif
    return try GameRenderer(device: device)
  }

  @MainActor private init(device: any MTLDevice, renderer: sending GameRenderer) {
    self.renderer = renderer
    super.init()
    layer.device = device
    layer.pixelFormat = GameRenderer.pixelFormat
    layer.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
    layer.isOpaque = true
    start()
  }

  /// Another game, or none. The threads stay.
  func show(_ session: GameSession?) {
    self.session.withLock { $0 = session }
    #if DEBUG
      seenBlocks.store(0, ordering: .relaxed)
    #endif
    change { $0.wake() }
  }

  private func start() {
    let rates = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
    run("Clock") { [self] in
      let clock = CADisplayLink(target: self, selector: #selector(refreshed))
      clock.preferredFrameRateRange = rates
      clock.add(to: .current, forMode: .common)
      self.clock = clock
    } follow: { [self] isOn in
      clock?.isPaused = !isOn
    }
    run("Picture") { [self] in
      let link = CAMetalDisplayLink(metalLayer: layer)
      link.delegate = self
      link.preferredFrameLatency = 1
      link.preferredFrameRateRange = rates
      link.add(to: .current, forMode: .common)
      self.link = link
    } follow: { [self] isOn in
      if isOn { drawn.frames = -1 }
      link?.isPaused = !isOn
    }
  }

  private func run(
    _ name: String, _ begin: @escaping @Sendable () -> Void, follow: @escaping @Sendable (Bool) -> Void
  ) {
    let thread = Thread { [self] in
      begin()
      threads.withLock { $0.append((CFRunLoopGetCurrent(), follow)) }
      tellThreads()
      CFRunLoopRun()
    }
    thread.name = name
    thread.qualityOfService = .userInteractive
    thread.start()
  }

  func follow(isPlaying: Bool, isInFront: Bool) {
    change { ($0.isPlaying, $0.isInFront) = (isPlaying, isInFront) }
  }

  /// Puts the picture in `frame`, on whole pixels.
  @MainActor func move(to frame: CGRect, scale: CGFloat) {
    let pixels = GameRenderer.pixels(in: frame, scale: scale)
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    layer.contentsScale = scale
    layer.frame = pixels.applying(CGAffineTransform(scaleX: 1 / scale, y: 1 / scale))
    layer.drawableSize = pixels.size
    CATransaction.commit()
    change { $0.wake() }
  }

  private func change(_ change: (inout ScreenWatch) -> Void) {
    watch.withLock { change(&$0) }
    tellThreads()
  }

  /// Each asks the watch once it gets there, so the last change always wins.
  private func tellThreads() {
    threads.withLock { threads in
      for (loop, follow) in threads {
        CFRunLoopPerformBlock(loop, CFRunLoopMode.commonModes.rawValue) { [self] in
          let isOn = watch.withLock { $0.isOn }
          follow(isOn)
          #if DEBUG
            following.withLock { $0[ObjectIdentifier(loop)] = isOn }
            askCount.add(1, ordering: .releasing)
          #endif
        }
        CFRunLoopWakeUp(loop)
      }
    }
  }

  /// The link's own two times, since a refresh that was missed doesn't make the screen slower.
  @objc private func refreshed(_ clock: CADisplayLink) {
    let session = session.withLock { $0 }
    let interval = clock.targetTimestamp - clock.timestamp
    session?.screenRefreshed(at: clock.targetTimestamp, interval: interval)
    #if DEBUG || METER
      Meter.shared?.count { $0.refreshed(at: CACurrentMediaTime(), interval: interval) }
    #endif
  }

  func metalDisplayLink(_ link: CAMetalDisplayLink, needsUpdate update: CAMetalDisplayLink.Update) {
    // This thread has no pool of its own, and the drawables must be given back.
    autoreleasepool { draw(update) }
  }

  private func draw(_ update: CAMetalDisplayLink.Update) {
    let session = session.withLock { $0 }
    let now = (frames: session?.framesPlayed ?? -1, width: update.drawable.texture.width)
    #if DEBUG || METER
      Meter.shared?.count { [isNew = now != drawn] in $0.asked(at: update.targetPresentationTimestamp, isNew: isNew) }
    #endif
    guard let session, now != drawn else {
      let isOn = watch.withLock { watch in
        watch.refreshed(drew: false)
        return watch.isOn
      }
      if !isOn { tellThreads() }
      return
    }
    session.withNewestPicture { picture, frame in
      guard let commands = renderer.draw(picture, on: update.drawable.texture) else { return }
      let shownFrame = Int(frame)
      #if DEBUG || METER
        if let meter = Meter.shared {
          commands.addCompletedHandler { done in
            if done.error == nil { meter.count { $0.game(done.gpuEndTime - done.gpuStartTime) } }
          }
          #if targetEnvironment(simulator)
            // It can't say when a picture came on, so this is when it should.
            meter.count { $0.shown(shownFrame, at: update.targetPresentationTimestamp) }
          #else
            update.drawable.addPresentedHandler { shown in
              meter.count { $0.shown(shownFrame, at: shown.presentedTime) }
            }
          #endif
          meter.count { $0.handed(shownFrame, at: CACurrentMediaTime()) }
        }
      #endif
      commands.present(update.drawable)
      commands.commit()
      drawn = (frames: shownFrame, width: now.width)
      watch.withLock { $0.refreshed(drew: true) }
      #if DEBUG
        findDot(in: picture)
      #endif
    }
  }

  #if DEBUG
    private let following = Mutex<[ObjectIdentifier: Bool]>([:])

    /// How many of its threads follow the screen now.
    var links: Int { following.withLock { $0.values.count { $0 } } }

    private let askCount = Atomic(0)

    /// How often one of them has asked whether to.
    var asks: Int { askCount.load(ordering: .acquiring) }

    private let place = Atomic(0), seenBlocks = Atomic(0), seenA = Atomic(0)

    /// In how many pictures the made-up game showed A held.
    var picturesWithA: Int { seenA.load(ordering: .relaxed) }

    /// The number the made-up game has saved. It shows that many blocks while Select is held.
    var blocks: Int { seenBlocks.load(ordering: .relaxed) }

    /// Where the made-up game's white dot is, for the tests.
    var dot: String { "x=\(place.load(ordering: .relaxed) >> 8) y=\(place.load(ordering: .relaxed) & 255)" }

    private func findDot(in picture: UnsafeRawBufferPointer) {
      let count = stride(from: 1, to: 240, by: 4).count { picture[(138 * 240 + $0) * 4 + 1] > 200 }
      if count > 0 { seenBlocks.store(count, ordering: .relaxed) }
      // Its square for A, lit, is yellow.
      if picture[(52 * 240 + 220) * 4] > 200, picture[(52 * 240 + 220) * 4 + 1] > 200 { seenA.add(1, ordering: .relaxed) }
      func isWhite(_ x: Int, _ y: Int) -> Bool { picture[(y * 240 + x) * 4..<(y * 240 + x) * 4 + 3].allSatisfy { $0 == 255 } }
      // It is four pixels wide, so one of every four finds it.
      for y in stride(from: 8, to: 92, by: 4) {
        for x in stride(from: 76, to: 164, by: 4) where isWhite(x, y) {
          let left = (0..<4).last { isWhite(x - $0, y) } ?? 0, up = (0..<4).last { isWhite(x, y - $0) } ?? 0
          return place.store((x - left) << 8 | (y - up), ordering: .relaxed)
        }
      }
    }
  #endif
}

/// Covers the screen, with the picture in `frame`.
struct GameView: UIViewRepresentable {
  let picture: GamePicture
  let frame: CGRect
  /// For the tests. Nil in a release.
  let report: () -> String?

  final class View: UIView {
    var frameOfGame = CGRect.zero
    var report: () -> String? = { nil }
    override var accessibilityFrame: CGRect {
      get { UIAccessibility.convertToScreenCoordinates(frameOfGame, in: self) }
      set {}
    }
    override var accessibilityValue: String? {
      get { report() }
      set {}
    }
  }

  func makeUIView(context: Context) -> View {
    let view = View()
    view.isUserInteractionEnabled = false
    view.layer.addSublayer(picture.layer)
    view.isAccessibilityElement = true
    view.accessibilityLabel = "Game"
    view.accessibilityTraits = .image
    return view
  }

  func updateUIView(_ view: View, context: Context) {
    (view.frameOfGame, view.report) = (frame, report)
    picture.move(to: frame, scale: context.environment.displayScale)
  }
}
