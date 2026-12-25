import CoreGraphics
import Foundation
import ImageIO
import Metal
import simd

/// Draws the on-screen controller lying on its table, in the approved mock-up's light. One thread owns it.
public final class ControllerRenderer {
  enum Failure: Error { case noGraphics }

  /// One moment of the controller. Places are in points from the top left of the whole picture.
  public struct Picture {
    public var size: CGSize
    public var scene: ControllerScene
    /// The part of the picture the scene was laid out in.
    public var sceneFrame: CGRect
    /// The game covers this, so nothing is drawn there.
    public var hole: CGRect
    public var pose: ControllerPose
    public var scheme: Scheme
    /// Reduce Motion: light stays where it is instead of travelling.
    public var isCalm: Bool
    var dock: DockRenderer.Picture?
    /// The round key's place when it stands by itself.
    var loneKey: SIMD2<Float>

    public init(layout: ControllerLayout, size: CGSize, hole: CGRect, pose: ControllerPose, scheme: Scheme, isCalm: Bool) {
      (self.size, scene, sceneFrame) = (size, layout.scene, layout.sceneFrame)
      (self.hole, self.pose, self.scheme, self.isCalm) = (hole, pose, scheme, isCalm)
      loneKey = layout.loneKey
    }
  }

  /// How a new frame joins the ones before it. A small one is drawn at `scale` and stretched.
  public enum Step: Equatable, Sendable {
    /// Forgets them. A change of size does too, whatever it is asked for.
    case fresh(scale: CGFloat = 1)
    /// Mixed half and half.
    case moving(scale: CGFloat)
    /// The first, second… frame at rest. Each is shifted by less than a pixel, so together they are smooth.
    /// It can come in strips from the top down, so the game never waits long for the graphics chip.
    case resting(Int, scale: CGFloat = 1, strip: Int = 0, of: Int = 1)
  }

  public static let pixelFormat = MTLPixelFormat.bgra8Unorm
  /// The most frames worth mixing at rest.
  public static let restingFrames = 12
  /// Finer than the screen's steps, so mixing by halves leaves nothing behind.
  private static let mixFormat = MTLPixelFormat.rgba16Float

  private let device: any MTLDevice
  private let queue: any MTLCommandQueue
  private let controller, mixed, shown: any MTLRenderPipelineState
  private let marks: any MTLTexture
  private let dock: DockRenderer
  private var mix, small: (any MTLTexture)?
  private var shot = 0

  /// Compiles its shaders, so make it off the main thread.
  public init(device: any MTLDevice) throws {
    guard let source = Bundle.module.url(forResource: "Controller.metal", withExtension: "txt"),
      let queue = device.makeCommandQueue()
    else { throw Failure.noGraphics }
    let library = try device.makeLibrary(source: String(contentsOf: source, encoding: .utf8), options: nil)
    func pipeline(_ name: String, _ format: MTLPixelFormat) throws -> any MTLRenderPipelineState {
      let plan = MTLRenderPipelineDescriptor()
      plan.vertexFunction = library.makeFunction(name: "cover")
      plan.fragmentFunction = library.makeFunction(name: name)
      let colour = plan.colorAttachments[0]!
      colour.pixelFormat = format
      if format == Self.mixFormat {
        colour.isBlendingEnabled = true
        (colour.sourceRGBBlendFactor, colour.destinationRGBBlendFactor) = (.blendAlpha, .oneMinusBlendAlpha)
        (colour.sourceAlphaBlendFactor, colour.destinationAlphaBlendFactor) = (.blendAlpha, .oneMinusBlendAlpha)
      }
      return try device.makeRenderPipelineState(descriptor: plan)
    }
    (self.device, self.queue) = (device, queue)
    controller = try pipeline("controller", Self.mixFormat)
    mixed = try pipeline("paste", Self.mixFormat)
    shown = try pipeline("paste", Self.pixelFormat)
    marks = try Self.marks(on: queue)
    dock = try DockRenderer(device: device)
  }

  /// Fills `target`, which has `ratio` pixels a point. The caller shows it and commits.
  /// Nil when the graphics chip has no room.
  public func draw(_ picture: Picture, _ step: Step, ratio: CGFloat, on target: any MTLTexture) -> (any MTLCommandBuffer)? {
    guard let commands = queue.makeCommandBuffer() else { return nil }
    let size = SIMD2(target.width, target.height)
    let isNew = mix.map { SIMD2($0.width, $0.height) != size } ?? true
    if isNew { mix = texture(size) }
    guard let mix else { return nil }

    var (scale, share, strip, strips) = (CGFloat(1), Float(1), 0, 1)
    switch step {
    case .fresh(let small): scale = small
    case .moving(let small): (scale, share) = (small, 0.5)
    case .resting(let count, let small, let part, let parts):
      (scale, share, strip, strips) = (small, 1 / Float(count + 1), part, parts)
    }
    if case .fresh = step {
      shot = 0
      dock.forget()
    }
    if let docked = picture.dock, !dock.prepare(docked, ratio: ratio, in: commands) { return nil }
    if isNew { (shot, share, strip, strips) = (0, 1, 0, 1) }
    if strip == 0 { shot = shot % 32 + 1 }
    func rows(_ height: Int) -> Range<Int> { height * strip / strips..<height * (strip + 1) / strips }
    let jitter = SIMD2(Self.halton(shot, 2), Self.halton(shot, 3)) - 0.5

    if scale < 1 {
      let least = SIMD2(Int((CGFloat(size.x) * scale).rounded()), Int((CGFloat(size.y) * scale).rounded()))
      if small.map({ SIMD2($0.width, $0.height) != least }) ?? true { small = texture(least) }
      guard let small else { return nil }
      pass(commands, to: small, controller, rows: rows(least.y), keeps: strip > 0) {
        bind(picture, ratio * scale, least, jitter, to: $0)
      }
      // Pixels are counted from the top, and the shift from the bottom.
      let shift = SIMD2(-jitter.x, jitter.y) / SIMD2<Float>(least)
      if strip == strips - 1 {
        pass(commands, to: mix, mixed, share: share) { Self.bind(small, over: size, shift: shift, to: $0) }
      }
    } else {
      pass(commands, to: mix, controller, share: share, rows: rows(size.y)) { bind(picture, ratio, size, jitter, to: $0) }
    }
    pass(commands, to: target, shown) {
      Self.bind(mix, over: size, shift: .zero, to: $0)
    } then: {
      if let docked = picture.dock { dock.place(docked, ratio: ratio, with: $0) }
    }
    return commands
  }

  private func pass(
    _ commands: any MTLCommandBuffer, to target: any MTLTexture, _ pipeline: any MTLRenderPipelineState,
    share: Float = 1, rows: Range<Int>? = nil, keeps: Bool = false, _ bind: (any MTLRenderCommandEncoder) -> Void,
    then more: (any MTLRenderCommandEncoder) -> Void = { _ in }
  ) {
    let pass = MTLRenderPassDescriptor()
    pass.colorAttachments[0].texture = target
    pass.colorAttachments[0].loadAction = keeps || share < 1 ? .load : .clear
    guard let encoder = commands.makeRenderCommandEncoder(descriptor: pass) else { return }
    encoder.setRenderPipelineState(pipeline)
    encoder.setBlendColor(red: 0, green: 0, blue: 0, alpha: share)
    if let rows { encoder.setScissorRect(.init(x: 0, y: rows.lowerBound, width: target.width, height: rows.count)) }
    bind(encoder)
    encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
    more(encoder)
    encoder.endEncoding()
  }

  private static func bind(
    _ picture: any MTLTexture, over size: SIMD2<Int>, shift: SIMD2<Float>, to encoder: any MTLRenderCommandEncoder
  ) {
    var map = SIMD4(lowHalf: 1 / SIMD2<Float>(size), highHalf: shift)
    encoder.setFragmentBytes(&map, length: MemoryLayout.stride(ofValue: map), index: 0)
    encoder.setFragmentTexture(picture, index: 0)
  }

  // MARK: What the shader reads. Each struct matches one in Controller.metal.txt.

  private struct Look {
    var size, jitter, origin: SIMD2<Float>
    var unit, eye: Float
    var hole, shell, place: SIMD4<Float>
    var film, body, deep: SIMD3<Float>
    var turn: simd_float3x3
    /// Metal copies whole strides, and with these the struct is as long as one.
    var dockY, calm, point, lone: Float
  }

  private func bind(
    _ picture: Picture, _ ratio: CGFloat, _ size: SIMD2<Int>, _ jitter: SIMD2<Float>,
    to encoder: any MTLRenderCommandEncoder
  ) {
    let (scene, pose, frame) = (picture.scene, picture.pose, picture.sceneFrame)
    let pixels = SIMD2<Float>(size)
    let hole = picture.hole.applying(CGAffineTransform(scaleX: ratio, y: ratio))
    let (cosY, sinY, cosX, sinX) = (cos(pose.yaw), sin(pose.yaw), cos(pose.pitch), sin(pose.pitch))
    var look = Look(
      size: pixels, jitter: jitter,
      origin: SIMD2(Float(frame.midX * ratio), pixels.y - Float(frame.midY * ratio)),
      unit: Float(frame.width * ratio) / (2 * scene.halfWidth), eye: ControllerScene.eye,
      hole: SIMD4(Float(hole.minX), Float(hole.minY), Float(hole.maxX), Float(hole.maxY)),
      shell: SIMD4(scene.bodyHalf.x, scene.bodyHalf.y, scene.bodyCorner, scene.shoulder),
      place: SIMD4(scene.bodyCentre.x, scene.bodyCentre.y, pose.lift, pose.present),
      film: picture.scheme.film, body: picture.scheme.body, deep: picture.scheme.deep,
      turn: simd_float3x3([cosY, sinX * sinY, -cosX * sinY], [0, cosX, sinX], [sinY, -sinX * cosY, cosX * cosY]),
      dockY: scene.dock.y, calm: picture.isCalm ? 1 : 0, point: Float(ratio), lone: pose.roundKeyUp)
    encoder.setFragmentBytes(&look, length: MemoryLayout<Look>.stride, index: 0)

    let keys = scene.keys.enumerated().flatMap { index, key -> [SIMD4<Float>] in
      let centre = (index == 10 && pose.roundKeyUp > 0 ? picture.loneKey : key.centre) - scene.bodyCentre
      return [
        SIMD4(lowHalf: centre, highHalf: key.half),
        // A key goes down by .052 when it is held.
        SIMD4(pose.sink[index] * 0.052, pose.glow[index], key.angle, key.corner),
        SIMD4(Self.markHalf(index, key.half), 0, 0, 0),
      ]
    }
    encoder.setFragmentBytes(keys, length: MemoryLayout<SIMD4<Float>>.stride * keys.count, index: 1)
    let traces = zip(scene.traces, pose.pulses).flatMap { trace, pulses -> [SIMD4<Float>] in
      let none = [SIMD4<Float>](repeating: [-1, 0, 0, 0], count: ControllerMotion.pulsesPerKey)
      let lights = pulses.map { SIMD4($0.age, $0.pressed ? 1 : 0, $0.from, 0) } + none
      return [SIMD4(trace.start.x, trace.start.y, trace.run, trace.pin)] + lights.prefix(none.count)
    }
    encoder.setFragmentBytes(traces, length: MemoryLayout<SIMD4<Float>>.stride * traces.count, index: 2)
    encoder.setFragmentTexture(marks, index: 0)
  }

  /// Marks grow with their keys, a little less so they don't shout.
  static func markHalf(_ index: Int, _ half: SIMD2<Float>) -> Float {
    switch index {
    case 0, 1: 0.16 * 0.86 * half.x / 0.14
    case 2, 3: 0.16 * 0.86 * half.y / 0.058
    case 4...7: 0.16 * 0.88 * half.x / 0.115
    case 8, 9: 0.16 * 0.86 * half.y / 0.066
    default: 0.16 * 0.88 * half.x / 0.118
    }
  }

  // MARK: Textures

  private func texture(_ size: SIMD2<Int>) -> (any MTLTexture)? {
    let plan = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: Self.mixFormat, width: size.x, height: size.y, mipmapped: false)
    (plan.usage, plan.storageMode) = ([.renderTarget, .shaderRead], .private)
    return device.makeTexture(descriptor: plan)
  }

  /// The marks on the keys, in their order: four across, 256 pixels for .32 units, white on black. Chrome drew them
  /// with `src/emulator/controller/glyphs.ts`, 600 to a unit. The tray's is three boxes of x, y, width, height, corner:
  /// -15 -33 30 9 4.5 and -18 4 36 9 4 are filled, -34 -12 68 44 10 is a round-joined line 10 wide. y points down.
  static let marks: CGImage? = {
    guard let file = Bundle.module.url(forResource: "key-marks", withExtension: "png"),
      let source = CGImageSourceCreateWithURL(file as CFURL, nil)
    else { return nil }
    return CGImageSourceCreateImageAtIndex(source, 0, nil)
  }()

  private static func marks(on queue: any MTLCommandQueue) throws -> any MTLTexture {
    let plan = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .r8Unorm, width: 1024, height: 768, mipmapped: true)
    guard let image = marks,
      let page = CGContext(
        data: nil, width: 1024, height: 768, bitsPerComponent: 8, bytesPerRow: 1024,
        space: image.colorSpace ?? CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue),
      let bytes = page.data,
      let texture = queue.device.makeTexture(descriptor: plan), let commands = queue.makeCommandBuffer(),
      let encoder = commands.makeBlitCommandEncoder()
    else { throw Failure.noGraphics }
    page.draw(image, in: CGRect(x: 0, y: 0, width: 1024, height: 768))
    // The bytes are the page's own, and go when it does.
    withExtendedLifetime(page) {
      texture.replace(region: MTLRegionMake2D(0, 0, 1024, 768), mipmapLevel: 0, withBytes: bytes, bytesPerRow: 1024)
    }
    encoder.generateMipmaps(for: texture)
    encoder.endEncoding()
    commands.commit()
    return texture
  }

  private static func halton(_ index: Int, _ base: Int) -> Float {
    var (index, part, sum) = (index, Float(1), Float(0))
    while index > 0 {
      part /= Float(base)
      sum += part * Float(index % base)
      index /= base
    }
    return sum
  }
}
