import Foundation

public struct Insets: Equatable, Sendable {
  public var top, leading, bottom, trailing: CGFloat

  public init(top: CGFloat = 0, leading: CGFloat = 0, bottom: CGFloat = 0, trailing: CGFloat = 0) {
    (self.top, self.leading, self.bottom, self.trailing) = (top, leading, bottom, trailing)
  }
}

/// The D-pad. `radius` is half the square that answers a finger.
public struct Pad: Equatable, Sendable {
  public let centre: CGPoint
  public let radius: CGFloat
}

public struct KeyArea: Equatable, Sendable {
  public let key: KeySet
  public let drawn, touch: CGRect
}

/// Where everything goes on a screen. The numbers are the approved look for 393 × 852 points,
/// in "The approved look" of `docs/superpowers/specs/2026-12-24-iphone-companion-design.md`.
public struct ControllerLayout: Equatable, Sendable {
  public let isSideways: Bool
  public let gameFrame: CGRect
  /// The dock's stage: 260 × 196 for a cartridge drawn 192 wide, with its floor 148 down.
  public let dockFrame: CGRect
  /// With a real controller attached, the keys are gone and these take over.
  public let attachedGameFrame, attachedDockFrame, attachedRoundKey: CGRect
  /// A finger here moves the cartridge.
  public let cartridge: CGRect
  public let dpad: Pad
  /// A, B, Select, Start, R and L.
  public let keys: [KeyArea]
  public let roundKey: CGRect
  /// The part of the screen the controller is drawn in.
  public let sceneFrame: CGRect
  public let scene: ControllerScene

  /// `scale` runs from 0.85 to 1.2 and stops growing when the keys no longer fit. `lift` is 0 for the
  /// lowest the thumbs' keys can go, 0.5 for the approved place and 1 for the highest.
  /// A short screen may have no room to lift them.
  public init(size: CGSize, safeArea: Insets, scale: Double = 1, lift: Double = 0.5) {
    let scale = min(max(scale, 0.85), 1.2)
    let lift = min(max(lift, 0), 1)
    let places =
      size.width > size.height
      ? Places(sideways: size, scale: scale, lift: lift)
      : Places(upright: size, safeArea: safeArea, scale: scale, lift: lift)

    isSideways = size.width > size.height
    gameFrame = places.game
    dockFrame = Self.stage(at: places.dock, scale: places.dockScale)
    let reach = max(44, 98 * places.dockScale)
    cartridge = CGRect(
      x: places.dock.x - reach, y: places.dock.y - 120 * places.dockScale, width: 2 * reach,
      height: 124 * places.dockScale)
    dpad = places.dpad
    keys = places.keys
    roundKey = places.roundKey.touch
    sceneFrame = places.sceneFrame
    scene = places.scene()

    if isSideways {
      let corner = max(cartridge.maxX, size.width - roundKey.minX)
      let width = min(
        size.height * 1.5, size.width - safeArea.leading - safeArea.trailing, size.width - 2 * corner)
      attachedGameFrame = CGRect(
        x: (size.width - width) / 2, y: (size.height - width / 1.5) / 2, width: width, height: width / 1.5)
      attachedDockFrame = dockFrame
      attachedRoundKey = roundKey
    } else {
      let middle = (safeArea.top + size.height - safeArea.bottom) / 2
      attachedGameFrame = CGRect(
        x: places.game.minX, y: middle - places.game.height / 2, width: places.game.width,
        height: places.game.height)
      let below = attachedGameFrame.maxY
      let unit = places.unit
      attachedDockFrame = Self.stage(
        at: CGPoint(x: size.width / 2 - 34 * unit, y: below + 91.2 * unit), scale: 0.6 * unit)
      attachedRoundKey = CGRect(
        centre: CGPoint(x: size.width / 2 + 96 * unit, y: below + 70.8 * unit), size: roundKey.size)
    }
  }

  private static func stage(at floor: CGPoint, scale: CGFloat) -> CGRect {
    CGRect(x: floor.x - 130 * scale, y: floor.y - 148 * scale, width: 260 * scale, height: 196 * scale)
  }
}

extension CGRect {
  init(centre: CGPoint, size: CGSize) {
    self.init(x: centre.x - size.width / 2, y: centre.y - size.height / 2, width: size.width, height: size.height)
  }

  var centre: CGPoint { CGPoint(x: midX, y: midY) }
}

/// One orientation's places, before they become a layout.
private struct Places {
  var game = CGRect.zero
  /// The middle of the cartridge's floor.
  var dock = CGPoint.zero
  var dockScale: CGFloat = 0
  var dpad = Pad(centre: .zero, radius: 0)
  /// How far an arrow is from the D-pad's middle, and how wide it is.
  var arrow: (out: CGFloat, side: CGFloat) = (0, 0)
  var keys: [KeyArea] = []
  var roundKey = KeyArea(key: [], drawn: .zero, touch: .zero)
  var body = CGRect.zero
  var sceneFrame = CGRect.zero
  /// This screen's size against the approved one.
  var unit: CGFloat = 1

  init(upright size: CGSize, safeArea: Insets, scale: CGFloat, lift: CGFloat) {
    unit = size.width / 393
    game = CGRect(x: 0, y: safeArea.top, width: size.width, height: size.width / 1.5)
    let edge = 14 * unit
    let lowTouch = CGSize(width: 60 * unit, height: max(44, 44 * unit))
    let lowKeys = size.height - safeArea.bottom - 2 * unit - lowTouch.height / 2
    let lowTop = lowKeys - lowTouch.height / 2

    /// `squeeze` goes from 0 to 1 on a short screen: first the dock gives way, and with it the top row.
    func rows(_ squeeze: CGFloat) -> (dockScale: CGFloat, top: CGFloat, row: CGFloat, thumbs: CGFloat) {
      let dockScale = 0.8 * unit * (1 - squeeze / 2)
      let row = unit * (1 - squeeze / 4)
      let top = game.maxY + 199.25 * dockScale
      return (dockScale, top, row, top + 70.2 * row + max(44, 52 * row) / 2)
    }
    var squeeze: CGFloat = 0
    // Room for a D-pad at no less than 65% of its approved size.
    while squeeze < 1 && lowTop - rows(squeeze).thumbs < 164 * unit * (1 - 0.35 * squeeze) { squeeze += 0.05 }
    let (dockScale, top, row, thumbs) = rows(squeeze)
    let widest = (size.width - 2 * edge) / 312
    let thumb = min(unit * scale, widest, (lowTop - thumbs) / 164)

    self.dockScale = dockScale
    dock = CGPoint(x: size.width / 2, y: game.maxY + 132 * dockScale)
    body = CGRect(
      x: 6 * unit, y: top, width: size.width - 12 * unit, height: size.height - 8 * unit - top)
    let shoulder = top + 38.7 * row
    let shoulderSize = CGSize(width: 104 * unit, height: 34 * row)
    let shoulderTouch = CGSize(width: 120 * unit, height: max(44, 52 * row))
    let low = CGSize(width: 46 * unit, height: 29 * unit)

    let half = 82 * thumb
    let highest = thumbs + half
    let lowest = lowTop - half
    let approved = min(max(size.height - 193.4 * unit, highest), lowest)
    let y = Self.lifted(lift, lowest: lowest, approved: approved, highest: highest)
    dpad = Pad(centre: CGPoint(x: edge + half, y: y), radius: half)
    arrow = (53 * thumb, 51.9 * thumb)
    let a = CGPoint(x: size.width - edge - 37 * thumb, y: y - 21 * thumb)
    let b = CGPoint(x: a.x - 74 * thumb, y: y + 15 * thumb)
    let face = CGSize(width: 64 * thumb, height: 58.9 * thumb)
    let faceTouch = CGSize(width: 74 * thumb, height: 74 * thumb)
    let middle = size.width / 2
    keys = [
      Self.area(.a, a, face, faceTouch), Self.area(.b, b, face, faceTouch),
      Self.area(.select, CGPoint(x: middle - 31 * unit, y: lowKeys), low, lowTouch),
      Self.area(.start, CGPoint(x: middle + 31 * unit, y: lowKeys), low, lowTouch),
      Self.area(.r, CGPoint(x: size.width - 74 * unit, y: shoulder), shoulderSize, shoulderTouch),
      Self.area(.l, CGPoint(x: 74 * unit, y: shoulder), shoulderSize, shoulderTouch),
    ]
    let round = max(44, 52 * row)
    roundKey = Self.area(
      [], CGPoint(x: middle, y: top + 70.2 * row), CGSize(width: 42 * row, height: 38.7 * row),
      CGSize(width: round, height: round))
    sceneFrame = CGRect(x: 0, y: game.maxY, width: size.width, height: size.height - game.maxY)
  }

  init(sideways size: CGSize, scale: CGFloat, lift: CGFloat) {
    unit = size.height / 393
    let thumb = unit * scale
    let side = 138 * max(thumb, unit)
    let width = min((size.height - 9 * unit) * 1.5, size.width - 2 * side)
    game = CGRect(centre: CGPoint(x: size.width / 2, y: size.height / 2), size: CGSize(width: width, height: width / 1.5))
    dock = CGPoint(x: 80 * unit, y: 126 * unit)
    dockScale = 0.4375 * unit
    body = CGRect(origin: .zero, size: size).insetBy(dx: 6 * unit, dy: 6 * unit)

    let lowBottom = 191.6 * unit + max(44, 44 * unit) / 2
    let half = 66.5 * thumb
    let lowest = size.height - 10 * unit - half
    let y = Self.lifted(lift, lowest: lowest, approved: lowest, highest: lowBottom + half)
    dpad = Pad(centre: CGPoint(x: 5 * unit + half, y: y), radius: half)
    arrow = (42.6 * thumb, 41.7 * thumb)
    let a = CGPoint(x: size.width - 5 * unit - 32.65 * thumb, y: y - 19 * thumb)
    let b = CGPoint(x: a.x - 65.3 * thumb, y: y + 17 * thumb)
    let face = CGSize(width: 55.3 * thumb, height: 50.9 * thumb)
    let faceTouch = CGSize(width: 65.3 * thumb, height: 65.3 * thumb)
    let low = CGSize(width: 44 * unit, height: 27 * unit)
    let lowTouch = CGSize(width: 60 * unit, height: max(44, 44 * unit))
    let shoulder = CGSize(width: 102 * unit, height: 27 * unit)
    let shoulderTouch = CGSize(width: 120 * unit, height: max(44, 50 * unit))
    keys = [
      Self.area(.a, a, face, faceTouch), Self.area(.b, b, face, faceTouch),
      Self.area(.select, CGPoint(x: 102 * unit, y: 191.6 * unit), low, lowTouch),
      Self.area(.start, CGPoint(x: size.width - 102 * unit, y: 191.6 * unit), low, lowTouch),
      Self.area(.r, CGPoint(x: size.width - 68 * unit, y: 44.6 * unit), shoulder, shoulderTouch),
      Self.area(.l, CGPoint(x: 68 * unit, y: 44.6 * unit), shoulder, shoulderTouch),
    ]
    let round = max(44, 54 * unit)
    roundKey = Self.area(
      [], CGPoint(x: size.width - 68 * unit, y: 116.7 * unit), CGSize(width: 40 * unit, height: 36.8 * unit),
      CGSize(width: round, height: round))
    sceneFrame = CGRect(origin: .zero, size: size)
  }

  private static func area(_ key: KeySet, _ centre: CGPoint, _ drawn: CGSize, _ touch: CGSize) -> KeyArea {
    KeyArea(key: key, drawn: CGRect(centre: centre, size: drawn), touch: CGRect(centre: centre, size: touch))
  }

  private static func lifted(_ lift: CGFloat, lowest: CGFloat, approved: CGFloat, highest: CGFloat) -> CGFloat {
    lift < 0.5
      ? lowest + (approved - lowest) * lift * 2
      : approved + (highest - approved) * (lift - 0.5) * 2
  }

  /// The same places in the renderer's units.
  func scene() -> ControllerScene {
    let points = 150 * unit
    let halfWidth = Float(sceneFrame.width / points / 2)
    func place(_ point: CGPoint) -> SIMD2<Float> {
      ControllerScene.onKeys(point, in: sceneFrame, halfWidth: halfWidth)
    }
    // The table leans away, so what is drawn is lower than it is long.
    let flat = CGFloat(cos(ControllerScene.tilt))
    func half(_ size: CGSize) -> SIMD2<Float> {
      SIMD2(Float(size.width / points / 2), Float(size.height / flat / points / 2))
    }
    func key(_ area: KeyArea, corner: CGFloat, angle: Float = 0) -> ControllerScene.Key {
      let half = half(area.drawn.size)
      return .init(
        key: area.key, centre: place(area.drawn.centre), half: half, angle: angle,
        corner: min(half.x, half.y) * Float(corner))
    }
    func arrowKey(_ key: KeySet, _ x: CGFloat, _ y: CGFloat) -> ControllerScene.Key {
      let half = Float(arrow.side / points / 2)
      let centre = CGPoint(x: dpad.centre.x + x * arrow.out, y: dpad.centre.y + y * arrow.out * flat)
      return .init(key: key, centre: place(centre), half: SIMD2(half, half), angle: 0, corner: half * 0.42)
    }

    let lean = Float(10 * Double.pi / 180)
    let drawn = [
      key(keys[0], corner: 0.5), key(keys[1], corner: 0.5), key(keys[2], corner: 0.96),
      key(keys[3], corner: 0.96), arrowKey(.right, 1, 0), arrowKey(.left, -1, 0), arrowKey(.up, 0, -1),
      arrowKey(.down, 0, 1), key(keys[4], corner: 0.68, angle: -lean), key(keys[5], corner: 0.68, angle: lean),
      key(roundKey, corner: 0.98),
    ]

    // Where each key's trace comes in the dock, from the left.
    let ranks: [CGFloat] = [9, 7, 5, 6, 4, 0, 2, 3, 8, 1]
    let traces = ranks.map { rank in
      let lane =
        isLeft(rank) ? dock.x - (31 + 8 * (5 - rank)) * laneScale : dock.x + (31 + 8 * (rank - 6)) * laneScale
      let pin = dock.x + (rank - 4.5) * 12.9 * dockScale
      // Inner traces turn first, so none cross.
      let step = isLeft(rank) ? rank : 9 - rank
      let run = place(CGPoint(x: lane, y: dock.y + 51 * dockScale + 2.5 * unit * step))
      return ControllerScene.Trace(lane: run.x, run: run.y, pin: place(CGPoint(x: pin, y: dock.y)).x)
    }

    let middle = place(body.centre)
    return ControllerScene(
      keys: drawn, traces: traces, bodyCentre: middle, bodyHalf: half(body.size), dock: place(dock),
      bodyCorner: Float(44 * unit / points), halfWidth: halfWidth,
      shoulder: Float((body.width / 2 - 108 * unit) / points))
  }

  private func isLeft(_ rank: CGFloat) -> Bool { rank < 6 }
  /// Sideways the small dock is close to the edge, so the traces are closer together.
  private var laneScale: CGFloat { dockScale / 0.8 }
}
