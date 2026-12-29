@testable import CartridgeKit
import Foundation
import ImageIO
import Metal
import Testing
import UniformTypeIdentifiers

private let device = MTLCreateSystemDefaultDevice()
/// False skips the tests that draw. GitHub's Macs must draw, so there they fail instead.
let canDraw = device != nil || ProcessInfo.processInfo.environment["CI"] != nil

/// A drawing as red, green, blue and alpha for each pixel, from the top left.
struct Drawing {
  let width, height: Int
  var bytes: [UInt8]

  init(width: Int, height: Int) {
    (self.width, self.height, bytes) = (width, height, [UInt8](repeating: 0, count: width * height * 4))
  }

  init(png: URL) throws {
    let source = try #require(CGImageSourceCreateWithURL(png as CFURL, nil), "there is no \(png.lastPathComponent)")
    let image = try #require(CGImageSourceCreateImageAtIndex(source, 0, nil))
    self.init(width: image.width, height: image.height)
    try #require(page()).draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
  }

  /// What was drawn on `target`, which holds blue first.
  init(_ target: any MTLTexture) {
    self.init(width: target.width, height: target.height)
    target.getBytes(
      &bytes, bytesPerRow: width * 4, from: MTLRegionMake2D(0, 0, width, height), mipmapLevel: 0)
    for pixel in stride(from: 0, to: bytes.count, by: 4) { bytes.swapAt(pixel, pixel + 2) }
  }

  mutating func page() -> CGContext? {
    CGContext(
      data: &bytes, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
      space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
  }

  mutating func write(png: URL) throws {
    let image = try #require(page()?.makeImage())
    let file = try #require(CGImageDestinationCreateWithURL(png as CFURL, UTType.png.identifier as CFString, 1, nil))
    CGImageDestinationAddImage(file, image, nil)
    #expect(CGImageDestinationFinalize(file))
  }

  /// Pixels with a colour more than 8 of 255 away: their share of the whole, and of the worst square of 128.
  func share(differingFrom other: Drawing) -> (whole: Double, worst: Double) {
    guard (width, height) == (other.width, other.height) else { return (1, 1) }
    var squares: [SIMD2<Int>: Int] = [:]
    for pixel in 0..<width * height
    where (pixel * 4..<pixel * 4 + 3).contains(where: { abs(Int(bytes[$0]) - Int(other.bytes[$0])) > 8 }) {
      squares[[pixel % width / 128, pixel / width / 128], default: 0] += 1
    }
    return (
      Double(squares.values.reduce(0, +)) / Double(width * height), Double(squares.values.max() ?? 0) / (128 * 128)
    )
  }

  func looksLike(_ other: Drawing) -> Bool {
    let share = share(differingFrom: other)
    return share.whole <= 0.005 && share.worst <= 0.015
  }
}

/// One of the approved pictures.
struct Look: CustomTestStringConvertible {
  var screen: Screen
  var keys: KeySet = []
  var isAttached = false
  var colour: String
  var name: String
  /// With the keys gone, only the stone is left, and that has no colour.
  var testDescription: String { isAttached ? name : "\(name)-\(colour)" }

  static let all = ["cobalt", "amber"].flatMap { colour in
    [
      Look(screen: .tall, colour: colour, name: "rest"), Look(screen: .tall, keys: .a, colour: colour, name: "a"),
      Look(screen: .tall, keys: [.up, .right], colour: colour, name: "diagonal"),
      Look(screen: .tall, isAttached: true, colour: colour, name: "attached"),
      Look(screen: .tallSideways, colour: colour, name: "sideways"),
    ]
  }

  var scheme: Scheme { Scheme.all.first { $0.id == colour }! }

  /// Two seconds after its keys went down.
  func pose() -> ControllerPose {
    var motion = ControllerMotion(scene: screen.layout().scene)
    motion.hold(keys, roundKey: false)
    motion.setAttached(isAttached)
    for _ in 0..<240 { _ = motion.advance(1.0 / 120, reduced: false) }
    return motion.pose
  }

  func picture() -> ControllerRenderer.Picture {
    let layout = screen.layout()
    var hole = isAttached ? layout.attachedGameFrame : layout.gameFrame
    if !layout.isSideways && !isAttached { hole = CGRect(x: hole.minX, y: 0, width: hole.width, height: hole.maxY) }
    return .init(
      layout: layout, size: screen.size, hole: hole, pose: pose(),
      scheme: scheme, isCalm: false)
  }
}

extension Screen {
  static let tall = upright[4]
  static let tallSideways = sideways[4]
}

/// Draws onto a texture instead of the screen.
final class Easel {
  let renderer: ControllerRenderer
  private let target: any MTLTexture
  private let ratio: CGFloat

  init(size: CGSize, ratio: CGFloat, renderer: ControllerRenderer? = nil) throws {
    let device = try #require(device)
    self.renderer = try renderer ?? ControllerRenderer(device: device)
    let place = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: ControllerRenderer.pixelFormat, width: Int(size.width * ratio), height: Int(size.height * ratio),
      mipmapped: false)
    (place.usage, place.storageMode) = (.renderTarget, .shared)
    (target, self.ratio) = (try #require(device.makeTexture(descriptor: place)), ratio)
  }

  func draw(_ picture: ControllerRenderer.Picture, _ step: ControllerRenderer.Step) throws {
    let commands = try #require(renderer.draw(picture, step, ratio: ratio, on: target))
    commands.commit()
    commands.waitUntilCompleted()
    #expect(commands.error == nil)
  }

  /// Whether there is no room for it. Like the app, it then shows nothing.
  func refuses(_ picture: ControllerRenderer.Picture) -> Bool {
    renderer.draw(picture, .fresh(), ratio: ratio, on: target) == nil
  }

  /// The picture as it is when drawing stops.
  func rest(_ picture: ControllerRenderer.Picture) throws -> Drawing {
    try draw(picture, .fresh())
    for count in 1...ControllerRenderer.restingFrames { try draw(picture, .resting(count)) }
    return drawing()
  }

  func drawing() -> Drawing { Drawing(target) }
}

@Suite(.enabled(if: canDraw, "this machine has no graphics")) struct LookControllerPictureTests {
  private static let approved = URL(filePath: #filePath).deletingLastPathComponent().appending(path: "Approved")

  /// CARTRIDGE_PICTURES=folder writes them there instead, at CARTRIDGE_RATIO pixels a point.
  /// Look at them, then copy those at 1 into Approved.
  @Test(arguments: Look.all) func theControllerLooksAsApproved(look: Look) throws {
    let settings = ProcessInfo.processInfo.environment
    if let folder = settings["CARTRIDGE_PICTURES"] {
      let ratio = CGFloat(Double(settings["CARTRIDGE_RATIO"] ?? "") ?? 1)
      var drawing = try Easel(size: look.screen.size, ratio: ratio).rest(look.picture())
      return try drawing.write(png: URL(filePath: folder).appending(path: "\(look.testDescription).png"))
    }
    let (drawing, approved) = try (draw(look), approved(look))
    #expect(drawing.looksLike(approved), "\(drawing.share(differingFrom: approved))")
  }

  private func draw(_ look: Look, _ change: (inout ControllerRenderer.Picture) -> Void = { _ in }) throws -> Drawing {
    var picture = look.picture()
    change(&picture)
    return try Easel(size: look.screen.size, ratio: 1).rest(picture)
  }

  private func approved(_ look: Look) throws -> Drawing {
    try Drawing(png: Self.approved.appending(path: "\(look.testDescription).png"))
  }

  @Test func aSmallChangeIsNotAsApproved() throws {
    let look = Look.all[0]
    let approved = try approved(look)
    for key in 0..<11 {
      let moved = try draw(look) { $0.scene = $0.scene.moving(key, by: 2 / 134) }
      #expect(!moved.looksLike(approved), "key \(key), 2 points: \(moved.share(differingFrom: approved))")
    }
    let coloured = try draw(look) { $0.scheme = Scheme.all.first { $0.id == "aurora" }! }
    #expect(!coloured.looksLike(approved))
  }

  @Test func theDockIsDrawnOverTheFinishedController() throws {
    let bare = Look.all[0].picture(), layout = Look.all[0].screen.layout()
    var docked = bare
    docked.dock = .init(frame: layout.dockFrame, seat: 2, dip: 0, fade: 1, scheme: bare.scheme, window: .madeUp)
    let easel = try Easel(size: bare.size, ratio: 1)
    let (before, after) = try (easel.rest(bare), easel.rest(docked))
    var changed = CGRect.null
    for y in 0..<before.height {
      for x in 0..<before.width where before.bytes[(y * before.width + x) * 4] != after.bytes[(y * before.width + x) * 4] {
        changed = changed.union(CGRect(x: x, y: y, width: 1, height: 1))
      }
    }
    #expect(layout.dockFrame.insetBy(dx: -1, dy: -1).contains(changed) && changed.width > layout.dockFrame.width * 0.9)
    docked.dock = nil
    #expect(try easel.rest(docked).bytes == before.bytes, "nothing of it is left")
  }

  // MARK: From one frame to the next

  @Test func afterAChangeOfSizeNothingOfTheOldPictureIsLeft() throws {
    let (held, rest, turned) = (Look.all[1].picture(), Look.all[0].picture(), Look.all[4].picture())
    let used = try Easel(size: held.size, ratio: 1)
    /// Whether each byte is what a renderer that has drawn nothing else makes.
    func isClean(_ picture: ControllerRenderer.Picture, _ step: ControllerRenderer.Step) throws -> Bool {
      try used.draw(held, .fresh())
      let (after, clean) = try (
        Easel(size: picture.size, ratio: 1, renderer: used.renderer), Easel(size: picture.size, ratio: 1)
      )
      for easel in [after, clean] { try easel.draw(picture, step) }
      return after.drawing().bytes == clean.drawing().bytes
    }
    #expect(try isClean(rest, .fresh()))
    #expect(try isClean(rest, .fresh(scale: 0.5)))
    // A new size needs no telling.
    for step in [.moving(scale: 0.5), .moving(scale: 1), .resting(1, strip: 1, of: 3)] as [ControllerRenderer.Step] {
      #expect(try isClean(turned, step), "\(step)")
    }
  }

  @Test(arguments: [1, 0.6] as [CGFloat]) func inStripsTheControllerLooksTheSame(scale: CGFloat) throws {
    let picture = Look.all[1].picture()
    let (whole, strips) = try (Easel(size: picture.size, ratio: 1), Easel(size: picture.size, ratio: 1))
    for easel in [whole, strips] { try easel.draw(picture, .fresh(scale: 0.5)) }
    for count in 1...3 {
      try whole.draw(picture, .resting(count, scale: scale))
      for strip in 0..<5 { try strips.draw(picture, .resting(count, scale: scale, strip: strip, of: 5)) }
    }
    #expect(strips.drawing().bytes == whole.drawing().bytes)
  }

  /// Halfway there after one frame, and all the way after several.
  @Test func movingFramesMixWithTheLast() throws {
    let (held, rest) = (Look.all[1].picture(), Look.all[0].picture())
    let easel = try Easel(size: held.size, ratio: 1)
    let layout = Look.all[1].screen.layout()
    /// Beside the letter on A.
    func brightness(_ drawing: Drawing) -> Int {
      let (x, y) = (Int(layout.keys[0].drawn.minX) + 10, Int(layout.keys[0].drawn.midY))
      return Int(drawing.bytes[(y * drawing.width + x) * 4])
    }
    let dark = brightness(try easel.rest(rest))
    try easel.draw(held, .moving(scale: 0.75))
    let half = brightness(easel.drawing())
    for _ in 0..<12 { try easel.draw(held, .moving(scale: 0.75)) }
    let after = brightness(easel.drawing())
    let light = brightness(try easel.rest(held))
    #expect(light > dark + 60 && abs(after - light) < 6)
    #expect(abs(half - (dark + light) / 2) < 6, "\(dark) \(half) \(light)")
  }

  /// A trace is lit all the way as soon as its key goes down, and stays as bright.
  @Test func withLessMotionTheLightDoesntTravel() throws {
    let look = Look.all[1]
    /// How bright A's trace is where it goes into the dock.
    func light(calm: Bool, after seconds: Double) throws -> Int {
      var motion = ControllerMotion(scene: look.screen.layout().scene)
      motion.hold(.a, roundKey: false)
      for _ in 0..<Int(seconds * 120) { _ = motion.advance(1.0 / 120, reduced: calm) }
      let drawing = try draw(look) { ($0.pose, $0.isCalm) = (motion.pose, calm) }
      let layout = look.screen.layout()
      let at = layout.scene.onScreen([layout.scene.traces[0].pin, layout.scene.dock.y - 0.1], height: 0, in: layout.sceneFrame)
      return (-3...3).map { Int(drawing.bytes[(Int(at.y) * drawing.width + Int(at.x) + $0) * 4 + 1]) }.max() ?? 0
    }
    let (soon, late) = try (light(calm: true, after: 0.05), light(calm: true, after: 2))
    #expect(try light(calm: false, after: 0.05) < soon - 40)
    #expect(abs(soon - late) < 4)
  }

  /// The game's lower edge catches a thin line of light above the shadow below it.
  @Test func theGamesLowerEdgeCatchesLight() throws {
    let look = Look.all[0]
    let picture = look.picture()
    let drawing = try draw(look)
    let edge = Int(ceil(picture.hole.maxY - 0.5))
    let across = (Int(picture.hole.minX) + 10)..<(Int(picture.hole.maxX) - 10)
    func average(_ row: Int) -> Double {
      Double(across.reduce(0) { $0 + Int(drawing.bytes[(row * drawing.width + $1) * 4]) }) / Double(across.count)
    }
    #expect(average(edge) > average(edge + 1) + 12, "\(average(edge)) vs \(average(edge + 1))")
  }

  /// Upright with on-screen keys, the bezel absorbs the notch/Dynamic Island in pure black from y = 0.
  @Test func uprightBezelAbsorbsTopSafeAreaInBlack() throws {
    let look = Look.all[0]
    let drawing = try draw(look)
    let topRows = 0..<Int(look.screen.layout().gameFrame.minY)
    for y in [topRows.lowerBound, topRows.upperBound / 2, topRows.upperBound - 1] {
      for x in [0, drawing.width / 2, drawing.width - 1] {
        let i = (y * drawing.width + x) * 4
        #expect(drawing.bytes[i] == 0 && drawing.bytes[i + 1] == 0 && drawing.bytes[i + 2] == 0, "(\(x), \(y))")
      }
    }
  }

  /// A smaller frame stretched to the screen lines up with a full one instead of shifting off-centre.
  @Test func aSmallFrameLinesUpWithAFullOne() throws {
    let look = Look.all[1]
    let picture = look.picture()
    let box = look.screen.layout().keys[0].drawn.insetBy(dx: -8, dy: -8)
    func centre(_ drawing: Drawing) -> (x: Double, y: Double) {
      var (wx, wy, total) = (0.0, 0.0, 0.0)
      for y in Int(box.minY)..<Int(box.maxY) {
        for x in Int(box.minX)..<Int(box.maxX) {
          let w = max(0, Double(drawing.bytes[(y * drawing.width + x) * 4]) - 80)
          wx += Double(x) * w
          wy += Double(y) * w
          total += w
        }
      }
      return (wx / total, wy / total)
    }
    let full = centre(try Easel(size: picture.size, ratio: 1).rest(picture))
    let small = try Easel(size: picture.size, ratio: 1)
    try small.draw(picture, .fresh(scale: 0.5))
    try small.draw(picture, .moving(scale: 0.5))
    try small.draw(picture, .moving(scale: 0.5))
    let stretched = centre(small.drawing())
    #expect(abs(stretched.x - full.x) < 0.3 && abs(stretched.y - full.y) < 0.3, "\(stretched) vs \(full)")
  }

  /// Mixing by halves settles all the way to the new picture, leaving no ghost of the old one.
  @Test func mixingByHalvesLeavesNothingOfTheOldPicture() throws {
    let look = Look.all[1]
    let (held, rest) = (look.picture(), Look.all[0].picture())
    let (fromHeld, fromRest) = try (Easel(size: held.size, ratio: 1), Easel(size: held.size, ratio: 1))
    try fromHeld.draw(held, .fresh())
    try fromRest.draw(rest, .fresh())
    for _ in 0..<16 {
      try fromHeld.draw(rest, .moving(scale: 1))
      try fromRest.draw(rest, .moving(scale: 1))
    }
    let (a, b) = (fromHeld.drawing(), fromRest.drawing())
    let box = look.screen.layout().keys[0].drawn
    var left = 0
    for y in Int(box.minY)..<Int(box.maxY) {
      for x in Int(box.minX)..<Int(box.maxX) {
        let i = (y * a.width + x) * 4
        if a.bytes[i] != b.bytes[i] || a.bytes[i + 1] != b.bytes[i + 1] || a.bytes[i + 2] != b.bytes[i + 2] {
          left += 1
        }
      }
    }
    #expect(left < 50, "\(left) pixels on A still differ after 16 moving frames")
  }
}

extension ControllerScene {
  fileprivate func moving(_ index: Int, by distance: Float) -> ControllerScene {
    var keys = keys
    let key = keys[index]
    keys[index] = Key(
      key: key.key, centre: key.centre + SIMD2(distance, 0), half: key.half, angle: key.angle, corner: key.corner)
    return ControllerScene(
      keys: keys, traces: traces, bodyCentre: bodyCentre, bodyHalf: bodyHalf, dock: dock, bodyCorner: bodyCorner,
      halfWidth: halfWidth, shoulder: shoulder)
  }
}
