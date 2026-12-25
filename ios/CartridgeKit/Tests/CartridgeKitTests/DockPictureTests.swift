@testable import CartridgeKit
import Foundation
import Metal
import Testing

private let device = MTLCreateSystemDefaultDevice()

/// One of the approved pictures of the dock, on the colour of its table.
private struct DockLook: CustomTestStringConvertible {
  var colour: String
  var name: String
  var seat: Float
  var isSideways = false
  var testDescription: String { "dock-\(name)-\(colour)" }

  static let all =
    ["cobalt", "amber"].flatMap { colour in
      [("seated", 2), ("half", 1.5), ("out", 1)].map { DockLook(colour: colour, name: $0.0, seat: $0.1) }
    } + [DockLook(colour: "cobalt", name: "sideways", seat: 2, isSideways: true)]

  /// The dock's stage by itself, with its corner on a whole point.
  func picture(window: WindowPicture? = .madeUp) -> DockRenderer.Picture {
    let frame = (isSideways ? Screen.tallSideways : .tall).layout().dockFrame
    return .init(
      frame: CGRect(origin: .zero, size: frame.size), seat: seat, dip: 0, fade: 1,
      scheme: Scheme.all.first { $0.id == colour }!, window: window)
  }
}

extension WindowPicture {
  /// Hills under a sky, with a different colour in every corner.
  static let madeUp = WindowPicture(
    width: 240, height: 160,
    pixels: Data(
      (0..<240 * 160).flatMap { pixel -> [UInt8] in
        let (x, y) = (pixel % 240, pixel / 240)
        let isHill = y > 100 - (x * (240 - x)) / 300
        return isHill ? [UInt8(40 + x / 2), 150, 60, 255] : [90, UInt8(120 + y / 2), UInt8(255 - x / 2), 255]
      }))!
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

  /// Whether the graphics chip had room for its layers.
  func prepares(_ picture: DockRenderer.Picture) throws -> Bool {
    let commands = try #require(queue.makeCommandBuffer())
    defer { commands.commit() }
    return renderer.prepare(picture, ratio: ratio, in: commands)
  }

  func drawing(_ picture: DockRenderer.Picture) throws -> Drawing {
    try draw(picture)
    return Drawing(target)
  }
}

@Suite(.enabled(if: canDraw, "this machine has no graphics")) struct LookDockPictureTests {
  private static let approved = URL(filePath: #filePath).deletingLastPathComponent().appending(path: "Approved")

  /// CARTRIDGE_PICTURES and CARTRIDGE_RATIO work as they do for the controller. Those in Approved are at 2.
  @Test(arguments: DockLook.all) fileprivate func theCartridgeLooksAsApproved(look: DockLook) throws {
    let settings = ProcessInfo.processInfo.environment
    if let folder = settings["CARTRIDGE_PICTURES"] {
      var drawing = try draw(look.picture(), ratio: CGFloat(Double(settings["CARTRIDGE_RATIO"] ?? "") ?? 2))
      return try drawing.write(png: URL(filePath: folder).appending(path: "\(look.testDescription).png"))
    }
    let (drawing, approved) = try (draw(look.picture()), approved(look))
    #expect(drawing.looksLike(approved), "\(drawing.share(differingFrom: approved))")
  }

  @Test func aSmallChangeIsNotAsApproved() throws {
    let approved = try approved(DockLook.all[0])
    let changes: [(String, (inout DockRenderer.Picture) -> Void)] = [
      ("lifted by a point", { $0.seat -= 1 / 14 }), ("no picture", { $0.window = nil }),
      ("another colour", { picture in picture.scheme = Scheme.all.first { $0.id == "aurora" }! }),
      ("dipped by a point", { $0.dip = 1 }), ("a tenth gone", { $0.fade = 0.9 }),
    ]
    for (name, change) in changes {
      var picture = DockLook.all[0].picture()
      change(&picture)
      let drawing = try draw(picture)
      #expect(!drawing.looksLike(approved), "\(name): \(drawing.share(differingFrom: approved))")
    }
  }

  /// These are too small for the whole picture to tell.
  @Test(arguments: [(2, 26), (1.55, 14), (1, 0)] as [(Float, Int)])
  func theLampsAndLatchesFollowTheCartridge(seat: Float, lamps: Int) throws {
    var picture = DockLook.all[0].picture()
    picture.seat = seat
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

  private func approved(_ look: DockLook) throws -> Drawing {
    try Drawing(png: Self.approved.appending(path: "\(look.testDescription).png"))
  }

  // MARK: Only what changed is drawn again

  @Test func movingTheDockDrawsNothingAgain() throws {
    var picture = DockLook.all[0].picture()
    let easel = try DockEasel(size: picture.frame.size, ratio: 1)
    #expect(try easel.draw(picture) == 3)
    #expect(try easel.draw(picture) == 0)
    (picture.dip, picture.fade) = (3, 0.5)
    #expect(try easel.draw(picture) == 0)
    picture.seat = 1.5
    #expect(try easel.draw(picture) == 3)
    picture.window = nil
    #expect(try easel.draw(picture) == 1)
  }

  @Test func afterAChangeOfSizeNothingOfTheOldDockIsLeft() throws {
    let (sideways, upright) = (DockLook.all[6].picture(), DockLook.all[0].picture())
    let used = try DockEasel(size: upright.frame.size, ratio: 1)
    for picture in [upright, sideways] { try used.draw(picture) }
    let clean = try DockEasel(size: upright.frame.size, ratio: 1).drawing(upright)
    #expect(try used.drawing(upright).bytes == clean.bytes)
  }

  @Test func aWindowPictureWithNoRoomIsDrawnOnceThereIsSome() throws {
    let picture = DockLook.all[0].picture()
    let easel = try DockEasel(size: picture.frame.size, ratio: 1)
    let make = easel.renderer.makeTexture
    // Only the window's picture is kept in this format.
    easel.renderer.makeTexture = { $0.pixelFormat == .rgba8Unorm ? nil : make($0) }
    #expect(try !easel.prepares(picture), "so the whole frame is tried again")
    easel.renderer.makeTexture = make
    let clean = try DockEasel(size: picture.frame.size, ratio: 1).drawing(picture)
    #expect(try easel.drawing(picture).bytes == clean.bytes)
  }

  @Test func aFadedDockIsNotThere() throws {
    var picture = DockLook.all[0].picture()
    picture.fade = 0
    let drawing = try draw(picture)
    #expect(Set(drawing.bytes.enumerated().filter { $0.offset % 4 == 0 }.map(\.element)).count == 1)
  }

  @Test func aPictureOfTheWrongSizeIsRefused() {
    #expect(WindowPicture(width: 240, height: 160, pixels: Data(count: 10)) == nil)
    #expect(WindowPicture(width: 0, height: 0, pixels: Data()) == nil)
  }

  @Test func theDocksShaderCompiles() throws {
    let library = try #require(device).makeLibrary(source: DockRenderer.source(), options: nil)
    #expect(Set(library.functionNames) == ["cover", "dockBack", "dockFront", "cartridge", "paste"])
  }
}
