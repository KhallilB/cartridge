@testable import CartridgeKit
import Foundation
import Metal
import Testing

private let device = MTLCreateSystemDefaultDevice()

extension DockRenderer.Picture {
  /// The dock's stage by itself, with its corner on a whole point.
  fileprivate static func dock(on screen: Screen = .tall, seat: Float = 2) -> Self {
    .init(
      frame: CGRect(origin: .zero, size: screen.layout().dockFrame.size), seat: seat, dip: 0, fade: 1,
      scheme: Scheme.all.first { $0.id == "cobalt" }!)
  }
}

/// Draws the dock onto a table of one colour instead of the screen.
private final class DockEasel {
  let renderer: DockRenderer
  private let queue: any MTLCommandQueue
  private let target: any MTLTexture
  private let ratio: CGFloat

  init(size: CGSize, ratio: CGFloat) throws {
    let device = try #require(device)
    let place = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: ControllerRenderer.pixelFormat, width: Int(size.width * ratio), height: Int(size.height * ratio),
      mipmapped: false)
    (place.usage, place.storageMode) = (.renderTarget, .shared)
    (renderer, queue) = (try DockRenderer(device: device), try #require(device.makeCommandQueue()))
    (target, self.ratio) = (try #require(device.makeTexture(descriptor: place)), ratio)
  }

  /// How many of its layers had to be drawn again.
  @discardableResult func draw(_ picture: DockRenderer.Picture) throws -> Int {
    let before = renderer.layersDrawn
    let commands = try #require(queue.makeCommandBuffer())
    #expect(renderer.prepare(picture, ratio: ratio, in: commands))
    let pass = MTLRenderPassDescriptor()
    pass.colorAttachments[0].texture = target
    pass.colorAttachments[0].loadAction = .clear
    pass.colorAttachments[0].clearColor = MTLClearColor(red: 0.09, green: 0.1, blue: 0.115, alpha: 1)
    let encoder = try #require(commands.makeRenderCommandEncoder(descriptor: pass))
    renderer.place(picture, ratio: ratio, with: encoder)
    encoder.endEncoding()
    commands.commit()
    commands.waitUntilCompleted()
    #expect(commands.error == nil)
    return renderer.layersDrawn - before
  }

  func drawing(_ picture: DockRenderer.Picture) throws -> Drawing {
    try draw(picture)
    return Drawing(target)
  }
}

@Suite(.enabled(if: canDraw, "this machine has no graphics")) struct LookDockPictureTests {
  @Test(arguments: [(2, 26), (1.55, 14), (1, 0)] as [(Float, Int)])
  func theLampsAndLatchesFollowTheCartridge(seat: Float, lamps: Int) throws {
    let picture = DockRenderer.Picture.dock(seat: seat)
    let (drawing, unit) = (try draw(picture, ratio: 4), picture.frame.width / 260)
    /// Red, which gold and a lit lamp have and the dock doesn't, at a place in the dock's own size.
    func red(_ x: Double, _ y: Double) -> UInt8 {
      let (column, row) = (Int((130 + x) * unit * 4), Int((148 + y) * unit * 4))
      return drawing.bytes[(row * drawing.width + column) * 4]
    }
    let right = (0..<13).map { 6.75 + 4.5 * Double($0) }
    #expect((right + right.map { -$0 }).filter { red($0, 18.9) > 120 }.count == lamps)
    let latch = 7 * Double(seat) - 14
    for side in [-111.5, 111.5] {
      let reds = [-5.5, -3, 3, 5.5].map { red(side, latch + $0) }
      #expect(reds[0] < 60 && reds[1] > 100 && reds[2] > 100 && reds[3] < 60, "\(reds)")
    }
  }

  private func draw(_ picture: DockRenderer.Picture, ratio: CGFloat = 2) throws -> Drawing {
    try DockEasel(size: picture.frame.size, ratio: ratio).drawing(picture)
  }

  // MARK: Only what changed is drawn again

  @Test func movingTheDockDrawsNothingAgain() throws {
    var picture = DockRenderer.Picture.dock()
    let easel = try DockEasel(size: picture.frame.size, ratio: 1)
    #expect(try easel.draw(picture) == 2)
    #expect(try easel.draw(picture) == 0)
    (picture.dip, picture.fade) = (3, 0.5)
    #expect(try easel.draw(picture) == 0)
    picture.seat = 1.5
    #expect(try easel.draw(picture) == 2)
  }

  @Test func afterAChangeOfSizeNothingOfTheOldDockIsLeft() throws {
    let (sideways, upright) = (DockRenderer.Picture.dock(on: .tallSideways), DockRenderer.Picture.dock())
    let used = try DockEasel(size: upright.frame.size, ratio: 1)
    for picture in [upright, sideways] { try used.draw(picture) }
    let clean = try DockEasel(size: upright.frame.size, ratio: 1).drawing(upright)
    #expect(try used.drawing(upright).bytes == clean.bytes)
  }

  @Test func aFadedDockIsNotThere() throws {
    var picture = DockRenderer.Picture.dock()
    picture.fade = 0
    let drawing = try draw(picture)
    #expect(Set(drawing.bytes.enumerated().filter { $0.offset % 4 == 0 }.map(\.element)).count == 1)
  }

  @Test func theDocksShaderCompiles() throws {
    let library = try #require(device).makeLibrary(source: DockRenderer.source(), options: nil)
    #expect(Set(library.functionNames) == ["cover", "dockBack", "dockFront", "paste"])
  }
}
