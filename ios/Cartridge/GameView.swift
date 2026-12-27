import CartridgeKit
import SwiftUI
import Synchronization

/// Puts the game's picture on the screen from a thread of its own, and tells the game about every refresh.
/// It lasts as long as the app.
nonisolated final class GamePicture: NSObject, CAMetalDisplayLinkDelegate, @unchecked Sendable {
  let layer = CAMetalLayer()
  private let renderer: GameRenderer
  private let playing = Atomic(false)
  private let loop = Mutex<CFRunLoop?>(nil)

  // Only the drawing thread uses these.
  private var session: GameSession?
  private var link: CAMetalDisplayLink?
  private var lastTime: Double?
  private var drawn = (frames: -1, width: 0)
  private var idle = 0

  /// Compiling the shader takes a while, so that part leaves the main thread. The layer must be made on it.
  @MainActor static func make() async throws -> GamePicture {
    guard let device = MTLCreateSystemDefaultDevice() else { throw GameCoreError.noMemory }
    return GamePicture(device: device, renderer: try await renderer(for: device))
  }

  @concurrent private static func renderer(for device: any MTLDevice) async throws -> sending GameRenderer {
    try GameRenderer(device: device)
  }

  @MainActor private init(device: any MTLDevice, renderer: sending GameRenderer) {
    self.renderer = renderer
    super.init()
    layer.device = device
    layer.pixelFormat = GameRenderer.pixelFormat
    layer.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
    layer.isOpaque = true
  }

  func start(_ session: GameSession) {
    let thread = Thread { [self] in
      self.session = session
      let link = CAMetalDisplayLink(metalLayer: layer)
      link.delegate = self
      link.preferredFrameLatency = 1
      link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
      link.add(to: .current, forMode: .common)
      self.link = link
      loop.withLock { $0 = CFRunLoopGetCurrent() }
      CFRunLoopRun()
    }
    thread.name = "Picture"
    thread.qualityOfService = .userInteractive
    thread.start()
  }

  var isPlaying: Bool {
    get { playing.load(ordering: .relaxed) }
    set {
      playing.store(newValue, ordering: .relaxed)
      wake()
    }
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
    wake()
  }

  /// Draws again, and watches the screen for as long as the game plays.
  private func wake() {
    loop.withLock { loop in
      guard let loop else { return }
      CFRunLoopPerformBlock(loop, CFRunLoopMode.commonModes.rawValue) { [self] in
        drawn.frames = -1
        idle = 0
        link?.isPaused = false
      }
      CFRunLoopWakeUp(loop)
    }
  }

  func metalDisplayLink(_ link: CAMetalDisplayLink, needsUpdate update: CAMetalDisplayLink.Update) {
    // This thread has no pool of its own, and the drawables must be given back.
    autoreleasepool { refresh(link, update) }
  }

  private func refresh(_ link: CAMetalDisplayLink, _ update: CAMetalDisplayLink.Update) {
    guard let session else { return }
    let time = update.targetTimestamp
    // Every rate an iPhone's screen uses is 120 divided by a whole number.
    let refreshes = max(1, ((time - (lastTime ?? time)) * 120).rounded())
    session.screenRefreshed(at: time, interval: refreshes / 120)
    lastTime = time

    let now = (frames: session.framesPlayed, width: update.drawable.texture.width)
    guard now != drawn else {
      idle += 1
      if idle > 30, !isPlaying { (link.isPaused, lastTime) = (true, nil) }
      return
    }
    session.withNewestPicture { picture in
      guard let commands = renderer.draw(picture, on: update.drawable.texture) else { return }
      commands.present(update.drawable)
      commands.commit()
      (drawn, idle) = (now, 0)
      #if DEBUG
        findDot(in: picture)
      #endif
    }
  }

  #if DEBUG
    private let place = Atomic(0)

    /// Where the made-up game's white dot is, for the tests.
    var dot: String { "x=\(place.load(ordering: .relaxed) >> 8) y=\(place.load(ordering: .relaxed) & 255)" }

    private func findDot(in picture: UnsafeRawBufferPointer) {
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
