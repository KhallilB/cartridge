import CoreGraphics
import Foundation
import Metal
import simd

/// The picture in the cartridge's window. Two are equal only when they are the same one.
public final class WindowPicture: Equatable, Sendable {
  let width, height: Int
  let pixels: Data

  /// `pixels` holds red, green, blue and one unused byte for each, from the top left. Nil if they don't fill the size.
  public init?(width: Int, height: Int, pixels: Data) {
    guard width > 0, height > 0, pixels.count == width * height * 4 else { return nil }
    (self.width, self.height, self.pixels) = (width, height, pixels)
  }

  /// Metal wants a picture even when none is shown.
  fileprivate static let blank = WindowPicture(width: 1, height: 1, pixels: Data(count: 4))!

  public static func == (one: WindowPicture, other: WindowPicture) -> Bool { one === other }
}

/// Draws the dock and the cartridge in it over a finished picture, in the approved mock-up's light. One thread owns it.
final class DockRenderer {
  struct Picture {
    /// The dock's stage, in points.
    var frame: CGRect
    /// 1 when the cartridge stands out, 2 when it is home.
    var seat: Float
    /// How many points the dock is pushed down.
    var dip: CGFloat
    /// 0 is gone, 1 is there.
    var fade: Float
    var scheme: Scheme
    var window: WindowPicture?
  }

  /// From the back to the front, and what each one's look depends on.
  private struct Layer {
    let pipeline: any MTLRenderPipelineState
    /// In the dock's own size: how far under the stage's top it starts, and how high it is.
    let top, height: CGFloat
    let showsWindow: Bool
    var texture: (any MTLTexture)?
    var shown: Look?
  }

  private struct Look: Equatable {
    var width: Int
    var seat: Float
    var scheme: String
    var window: WindowPicture?
  }

  private let device: any MTLDevice
  private let pasted: any MTLRenderPipelineState
  private var layers: [Layer]
  private var window: (picture: WindowPicture, texture: any MTLTexture)?
  /// For the tests.
  private(set) var layersDrawn = 0

  static func source() throws -> String {
    try ["Dock.metal", "Cartridge.metal"].map { name in
      guard let file = Bundle.module.url(forResource: name, withExtension: "txt") else {
        throw ControllerRenderer.Failure.noGraphics
      }
      return try String(contentsOf: file, encoding: .utf8)
    }.joined()
  }

  /// Compiles its shaders, so make it off the main thread.
  init(device: any MTLDevice) throws {
    let library = try device.makeLibrary(source: Self.source(), options: nil)
    func pipeline(_ name: String, isBlended: Bool = false) throws -> any MTLRenderPipelineState {
      let plan = MTLRenderPipelineDescriptor()
      plan.vertexFunction = library.makeFunction(name: "cover")
      plan.fragmentFunction = library.makeFunction(name: name)
      let colour = plan.colorAttachments[0]!
      colour.pixelFormat = ControllerRenderer.pixelFormat
      colour.isBlendingEnabled = isBlended
      colour.destinationRGBBlendFactor = .oneMinusSourceAlpha
      colour.destinationAlphaBlendFactor = .oneMinusSourceAlpha
      return try device.makeRenderPipelineState(descriptor: plan)
    }
    self.device = device
    pasted = try pipeline("paste", isBlended: true)
    layers = [
      Layer(pipeline: try pipeline("dockBack"), top: 108, height: 90, showsWindow: false),
      // It stops at the dock's floor.
      Layer(pipeline: try pipeline("cartridge"), top: 0, height: 148, showsWindow: true),
      Layer(pipeline: try pipeline("dockFront"), top: 108, height: 90, showsWindow: false),
    ]
  }

  /// Draws the layers whose look has changed. `ratio` is pixels a point. False when the graphics chip has no room.
  func prepare(_ picture: Picture, ratio: CGFloat, in commands: any MTLCommandBuffer) -> Bool {
    guard picture.fade > 0 else { return true }
    let unit = picture.frame.width / 260
    let width = Int((picture.frame.width * ratio).rounded())
    // Finer than anyone can see, so a spring's last steps draw nothing.
    let seat = (picture.seat * 2000).rounded() / 2000
    for index in layers.indices {
      let layer = layers[index]
      let look = Look(
        width: width, seat: seat, scheme: picture.scheme.id, window: layer.showsWindow ? picture.window : nil)
      if look == layer.shown { continue }
      if layer.texture?.width != width {
        layers[index].shown = nil
        layers[index].texture = texture(width, Int((layer.height * unit * ratio).rounded()))
      }
      guard let texture = layers[index].texture else { return false }
      let pass = MTLRenderPassDescriptor()
      pass.colorAttachments[0].texture = texture
      pass.colorAttachments[0].loadAction = .dontCare
      guard let encoder = commands.makeRenderCommandEncoder(descriptor: pass) else { return false }
      encoder.setRenderPipelineState(layer.pipeline)
      var stage = Stage(picture.scheme, seat: seat, unit: Float(unit), width: width, hasPicture: look.window != nil)
      encoder.setFragmentBytes(&stage, length: MemoryLayout<Stage>.stride, index: 0)
      if layer.showsWindow { encoder.setFragmentTexture(loaded(look.window ?? .blank), index: 0) }
      encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
      encoder.endEncoding()
      layers[index].shown = look
      layersDrawn += 1
    }
    return true
  }

  /// Puts the prepared layers on what `encoder` draws.
  func place(_ picture: Picture, ratio: CGFloat, with encoder: any MTLRenderCommandEncoder) {
    guard picture.fade > 0 else { return }
    let unit = picture.frame.width / 260
    encoder.setRenderPipelineState(pasted)
    for layer in layers {
      guard let texture = layer.texture else { continue }
      let x = (picture.frame.minX * ratio).rounded()
      let y = ((picture.frame.minY + layer.top * unit + picture.dip) * ratio).rounded()
      var from = SIMD4<Float>(Float(x), Float(y), picture.fade, 0)
      encoder.setViewport(
        MTLViewport(
          originX: x, originY: y, width: Double(texture.width), height: Double(texture.height), znear: 0, zfar: 1))
      encoder.setFragmentBytes(&from, length: MemoryLayout.stride(ofValue: from), index: 0)
      encoder.setFragmentTexture(texture, index: 0)
      encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
    }
  }

  /// Matches the one in Dock.metal.txt. Metal copies whole strides, and this is as long as one.
  private struct Stage {
    var film, body, deep, metal, ridge: SIMD3<Float>
    var size, middle: SIMD2<Float>
    var point, unit, seat, hasPicture: Float

    init(_ scheme: Scheme, seat: Float, unit: Float, width: Int, hasPicture: Bool) {
      (film, body, deep, metal) = (scheme.film, scheme.body, scheme.deep, scheme.metal)
      // The first version's.
      ridge = scheme.ridges[1]
      (size, middle) = (SIMD2(260, 196) * unit, SIMD2(130, 105 - 17 * (2 - seat)) * unit)
      (point, self.unit, self.seat, self.hasPicture) = (260 * unit / Float(width), unit, seat, hasPicture ? 1 : 0)
    }
  }

  // MARK: Textures

  private func texture(_ width: Int, _ height: Int) -> (any MTLTexture)? {
    let plan = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: ControllerRenderer.pixelFormat, width: width, height: height, mipmapped: false)
    (plan.usage, plan.storageMode) = ([.renderTarget, .shaderRead], .private)
    return device.makeTexture(descriptor: plan)
  }

  private func loaded(_ picture: WindowPicture) -> (any MTLTexture)? {
    if let window, window.picture == picture { return window.texture }
    let plan = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: .rgba8Unorm, width: picture.width, height: picture.height, mipmapped: false)
    guard let texture = device.makeTexture(descriptor: plan) else { return nil }
    picture.pixels.withUnsafeBytes {
      texture.replace(
        region: MTLRegionMake2D(0, 0, picture.width, picture.height), mipmapLevel: 0, withBytes: $0.baseAddress!,
        bytesPerRow: picture.width * 4)
    }
    window = (picture, texture)
    return texture
  }
}
