import Foundation
import Metal

/// Draws the game's picture with hard pixel edges. One thread owns it.
public final class GameRenderer {
  enum Failure: Error { case noGraphics }

  public static let pixelFormat = MTLPixelFormat.bgra8Unorm

  private let queue: any MTLCommandQueue
  private let pipeline: any MTLRenderPipelineState
  /// One for each picture that may still be on its way to the screen, the oldest first.
  private var pictures: [Picture]

  private struct Picture {
    let texture: any MTLTexture
    /// Metal keeps it until it is drawn, so it is gone after that, or when the caller gave it up.
    weak var commands: (any MTLCommandBuffer)?
    var isFree: Bool { commands.map { $0.status == .completed || $0.status == .error } ?? true }
  }

  /// Compiles its shader, so make it off the main thread.
  public init(device: any MTLDevice) throws {
    guard let source = Bundle.module.url(forResource: "Game.metal", withExtension: "txt"),
      let queue = device.makeCommandQueue()
    else { throw Failure.noGraphics }
    self.queue = queue
    let library = try device.makeLibrary(source: String(contentsOf: source, encoding: .utf8), options: nil)
    let plan = MTLRenderPipelineDescriptor()
    plan.vertexFunction = library.makeFunction(name: "cover")
    plan.fragmentFunction = library.makeFunction(name: "game")
    plan.colorAttachments[0].pixelFormat = Self.pixelFormat
    pipeline = try device.makeRenderPipelineState(descriptor: plan)
    let picture = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: .rgba8Unorm, width: 240, height: 160, mipmapped: false)
    picture.storageMode = .shared
    pictures = (0..<3).compactMap { _ in device.makeTexture(descriptor: picture).map { Picture(texture: $0) } }
    guard pictures.count == 3 else { throw Failure.noGraphics }
  }

  /// Where the picture goes in `frame`, in the screen's pixels: 3:2, and as large as fits.
  /// Every pixel of the game gets the same size when that costs at most a twentieth of the width.
  public static func pixels(in frame: CGRect, scale: CGFloat) -> CGRect {
    // In thirds, so the height is whole too. The small extra is for widths that were divided and multiplied.
    let widest = (min(frame.width, frame.height * 1.5) * scale / 3 + 0.01).rounded(.down) * 3
    let even = (widest / 240).rounded(.down) * 240
    let width = even >= widest * 0.95 ? even : widest
    let size = CGSize(width: width, height: width / 1.5)
    return CGRect(
      x: (frame.midX * scale - size.width / 2).rounded(), y: (frame.midY * scale - size.height / 2).rounded(),
      width: size.width, height: size.height)
  }

  /// Fills `target`. The caller shows it and commits. Nil when the graphics chip has no room for another yet.
  public func draw(_ picture: UnsafeRawBufferPointer, on target: any MTLTexture) -> (any MTLCommandBuffer)? {
    guard pictures[0].isFree else { return nil }
    let pass = MTLRenderPassDescriptor()
    pass.colorAttachments[0].texture = target
    pass.colorAttachments[0].loadAction = .dontCare
    guard let bytes = picture.baseAddress, let commands = queue.makeCommandBuffer(),
      let encoder = commands.makeRenderCommandEncoder(descriptor: pass)
    else { return nil }
    let texture = pictures.removeFirst().texture
    pictures.append(Picture(texture: texture, commands: commands))
    texture.replace(region: MTLRegionMake2D(0, 0, 240, 160), mipmapLevel: 0, withBytes: bytes, bytesPerRow: 960)
    var size = SIMD2(UInt32(target.width), UInt32(target.height))
    encoder.setRenderPipelineState(pipeline)
    encoder.setFragmentTexture(texture, index: 0)
    encoder.setFragmentBytes(&size, length: MemoryLayout.size(ofValue: size), index: 0)
    encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
    encoder.endEncoding()
    return commands
  }
}
