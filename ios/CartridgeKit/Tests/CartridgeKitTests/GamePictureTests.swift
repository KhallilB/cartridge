import CartridgeKit
import Foundation
import Metal
import Testing

private let device = MTLCreateSystemDefaultDevice()

/// The game's picture, drawn without a screen.
@Suite(.enabled(if: canDraw, "this machine has no graphics")) struct LookGamePictureTests {
  /// Every pixel differs from its neighbours, and none is black, so a blur or a gap shows.
  private static let picture: [UInt8] = (0..<240 * 160).flatMap { index -> [UInt8] in
    let (x, y) = (index % 240, index / 240)
    return [UInt8(16 + x), UInt8(16 + y), (x + y) % 2 == 0 ? 40 : 220, 255]
  }

  @Test func aWideFrameIsFilledNoWiderThanItsHeightAllows() {
    let place = GameRenderer.pixels(in: CGRect(x: 0, y: 0, width: 600, height: 200), scale: 1)
    #expect(place == CGRect(x: 150, y: 0, width: 300, height: 200))
  }

  @Test func aWidthThatWasDividedAndMultipliedLosesNoPixels() {
    let points: CGFloat = 906.0 / 2 / 7 * 7
    #expect(points < 453, "just under, or this checks nothing")
    #expect(GameRenderer.pixels(in: CGRect(x: 0, y: 0, width: points, height: 1000), scale: 2).width == 906)
  }

  /// Red, green, blue and alpha for each pixel of a drawing this size.
  private func drawn(width: Int, height: Int) throws -> [UInt8] {
    let device = try #require(device)
    let renderer = try GameRenderer(device: device)
    let place = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: GameRenderer.pixelFormat, width: width, height: height, mipmapped: false)
    (place.usage, place.storageMode) = (.renderTarget, .shared)
    let texture = try #require(device.makeTexture(descriptor: place))
    let commands = try #require(Self.picture.withUnsafeBytes { renderer.draw($0, on: texture) })
    commands.commit()
    commands.waitUntilCompleted()
    #expect(commands.error == nil)
    var bytes = [UInt8](repeating: 0, count: width * height * 4)
    texture.getBytes(
      &bytes, bytesPerRow: width * 4, from: MTLRegionMake2D(0, 0, width, height), mipmapLevel: 0)
    bytes.withUnsafeMutableBufferPointer { bytes in
      for pixel in stride(from: 0, to: bytes.count, by: 4) { bytes.swapAt(pixel, pixel + 2) }
    }
    return bytes
  }

  /// How many rows don't match sharp-bilinear sampling of `Self.picture`.
  /// A graphics chip may round a colour by one step.
  private func wrongRows(width: Int, height: Int) throws -> Int {
    let bytes = try drawn(width: width, height: height)
    let (scaleX, scaleY) = (Double(width) / 240.0, Double(height) / 160.0)
    let xMap: [(i0: Int, i1: Int, b: Double)] = (0..<width).map { x in
      let px = (Double(x) + 0.5) / scaleX - 0.5
      let ix = Int(floor(px))
      let bx = min(max((px - Double(ix) - 0.5) * max(scaleX, 1) + 0.5, 0), 1)
      return (min(max(ix, 0), 239), min(max(ix + 1, 0), 239), bx)
    }
    let yMap: [(i0: Int, i1: Int, b: Double)] = (0..<height).map { y in
      let py = (Double(y) + 0.5) / scaleY - 0.5
      let iy = Int(floor(py))
      let by = min(max((py - Double(iy) - 0.5) * max(scaleY, 1) + 0.5, 0), 1)
      return (min(max(iy, 0), 159), min(max(iy + 1, 0), 159), by)
    }
    let pic = Self.picture
    var wrong = 0
    for y in 0..<height {
      let ym = yMap[y]
      let r0 = ym.i0 * 240, r1 = ym.i1 * 240, by = ym.b, invBy = 1 - by
      let rowOffset = y * width * 4
      var bad = false
      for x in 0..<width {
        let xm = xMap[x]
        let bx = xm.b, invBx = 1 - bx
        let p00 = (r0 + xm.i0) * 4, p10 = (r0 + xm.i1) * 4
        let p01 = (r1 + xm.i0) * 4, p11 = (r1 + xm.i1) * 4
        let dst = rowOffset + x * 4
        for c in 0..<3 {
          let top = Double(pic[p00 + c]) * invBx + Double(pic[p10 + c]) * bx
          let bot = Double(pic[p01 + c]) * invBx + Double(pic[p11 + c]) * bx
          let expected = Int((top * invBy + bot * by).rounded())
          if abs(Int(bytes[dst + c]) - expected) > 2 { bad = true; break }
        }
        if bad { break }
      }
      if bad { wrong += 1 }
    }
    return wrong
  }

  @Test(arguments: Screen.every, [2, 3] as [CGFloat])
  func thePictureIsSharpAndThreeByTwoOnEveryPhone(screen: Screen, scale: CGFloat) throws {
    let layout = screen.layout()
    for frame in [layout.gameFrame, layout.attachedGameFrame] {
      let place = GameRenderer.pixels(in: frame, scale: scale)
      let room = frame.applying(CGAffineTransform(scaleX: scale, y: scale))
      #expect(place == place.integral, "off the screen's pixels, iOS would blur it")
      #expect(place.width * 2 == place.height * 3)
      #expect(room.insetBy(dx: -1, dy: -1).contains(place))
      #expect(place.width >= room.width * 0.95 - 3, "as large as the room allows")
      #expect(abs(place.midX - room.midX) <= 1 && abs(place.midY - room.midY) <= 1)
      #expect(try wrongRows(width: Int(place.width), height: Int(place.height)) == 0)
    }
  }

  /// Points across, and full 3:2 pixels across when drawn at 3 pixels a point.
  @Test(arguments: [(402, 1206), (410, 1230), (393, 1179), (440, 1320), (240, 720)] as [(CGFloat, CGFloat)])
  func fillsFullThreeByTwoWidthInPixels(points: CGFloat, pixels: CGFloat) {
    let frame = CGRect(x: 0, y: 52, width: points, height: points / 1.5)
    #expect(GameRenderer.pixels(in: frame, scale: 3).width == pixels)
  }

  /// Hand-worked 1.5x sharp-bilinear check: interior pixels stay pure, straddling pixels blend 50/50.
  @Test func sharpBilinearKeepsInteriorsExactAndBlendsOnlyStraddlingEdges() throws {
    let bytes = try drawn(width: 360, height: 240)
    // Row 0 (pure texel row 0): texel 0 has blue 40, texel 1 has blue 220.
    // x=0 is pure texel 0 (40), x=1 straddles 0|1 (130), x=2 is pure texel 1 (220).
    let b0 = Int(bytes[0 * 4 + 2]), b1 = Int(bytes[1 * 4 + 2]), b2 = Int(bytes[2 * 4 + 2])
    #expect(abs(b0 - 40) <= 1, "x=0 should be pure texel 0, got \(b0)")
    #expect(abs(b1 - 130) <= 2, "x=1 should be 50/50 blend (130), got \(b1)")
    #expect(abs(b2 - 220) <= 1, "x=2 should be pure texel 1, got \(b2)")
  }

  /// The screen may still show one picture while the next is on its way.
  @Test func aNewPictureNeverChangesTheOneBefore() throws {
    let device = try #require(device)
    let renderer = try GameRenderer(device: device)
    let place = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: GameRenderer.pixelFormat, width: 240, height: 160, mipmapped: false)
    (place.usage, place.storageMode) = (.renderTarget, .shared)
    let drawings = try (1...3).map { shade in
      let texture = try #require(device.makeTexture(descriptor: place))
      let picture = [UInt8](repeating: UInt8(shade * 50), count: 240 * 160 * 4)
      return (texture, try #require(picture.withUnsafeBytes { renderer.draw($0, on: texture) }))
    }
    // All three are asked for before any is drawn.
    for (_, commands) in drawings { commands.commit() }
    for (index, (texture, commands)) in drawings.enumerated() {
      commands.waitUntilCompleted()
      var pixel = [UInt8](repeating: 0, count: 4)
      texture.getBytes(&pixel, bytesPerRow: 960, from: MTLRegionMake2D(120, 80, 1, 1), mipmapLevel: 0)
      #expect(abs(Int(pixel[0]) - (index + 1) * 50) <= 1)
    }
  }

  /// Turning the phone gives the screen new places to draw while the old ones are still on their way.
  @Test func aFourthPictureWaitsUntilTheFirstIsDrawn() throws {
    let device = try #require(device)
    let renderer = try GameRenderer(device: device)
    let place = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: GameRenderer.pixelFormat, width: 240, height: 160, mipmapped: false)
    place.usage = .renderTarget
    let target = try #require(device.makeTexture(descriptor: place))
    func draw() -> (any MTLCommandBuffer)? { Self.picture.withUnsafeBytes { renderer.draw($0, on: target) } }

    var waiting = try (1...3).map { _ in try #require(draw()) }
    #expect(draw() == nil)
    waiting[0].commit()
    waiting[0].waitUntilCompleted()
    waiting.append(try #require(draw()))
    #expect(draw() == nil)
  }

  @Test func aDrawingThatIsGivenUpMakesRoomForTheNext() throws {
    let device = try #require(device)
    let renderer = try GameRenderer(device: device)
    let place = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: GameRenderer.pixelFormat, width: 240, height: 160, mipmapped: false)
    place.usage = .renderTarget
    let target = try #require(device.makeTexture(descriptor: place))
    for _ in 1...8 {
      let isDrawn = autoreleasepool { Self.picture.withUnsafeBytes { renderer.draw($0, on: target) } != nil }
      #expect(isDrawn)
    }
  }
}
