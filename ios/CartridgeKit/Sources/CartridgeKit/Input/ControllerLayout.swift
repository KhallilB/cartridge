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
  public let cartridge, attachedCartridge: CGRect
  public let dpad: Pad
  /// A, B, Select, Start, R and L.
  public let keys: [KeyArea]
  public let roundKey: CGRect
  /// What the controller's body covers.
  public let body: CGRect
  /// The part of the screen the controller is drawn in.
  public let sceneFrame: CGRect
  public let scene: ControllerScene
  /// The sizes that differ on this screen, or nil when there is only one.
  public let sizes: ClosedRange<Double>?
  /// The heights that differ at this size, or nil without room for more than one.
  public let heights: ClosedRange<Double>?
  /// Some size leaves room for more than one height. The smallest leaves the most.
  public let canSetHeight: Bool

  /// What `scale` can be on some screen.
  public static let allSizes = 0.85...1.2

  /// `attachedRoundKey` in the scene, at the height of its top there.
  var loneKey: SIMD2<Float> {
    ControllerScene.onTable(attachedRoundKey.centre, height: 0.19, in: sceneFrame, halfWidth: scene.halfWidth)
  }

  /// The approved look has a `scale` of 1 and a `lift` of 0.5. More of each makes the thumbs' keys larger and higher.
  /// Outside `sizes` and `heights` they stay as they are at the nearest end.
  public init(size: CGSize, safeArea: Insets, scale: Double = 1, lift: Double = 0.5) {
    func arranged(at scale: Double) -> Places {
      size.width > size.height
        ? Places(sideways: size, safeArea: safeArea, scale: scale, lift: lift)
        : Places(upright: size, safeArea: safeArea, scale: scale, lift: lift)
    }
    let places = arranged(at: scale)
    canSetHeight = places.heights != nil || arranged(at: places.sizes.lowerBound).heights != nil
    sizes = places.sizes.upperBound - places.sizes.lowerBound > 0.01 ? places.sizes : nil
    heights = places.heights

    isSideways = size.width > size.height
    gameFrame = places.game
    dockFrame = Self.stage(at: places.dock, scale: places.dockScale)
    cartridge = Self.cartridge(in: dockFrame)
    dpad = places.dpad
    keys = places.keys
    roundKey = places.roundKey.touch
    body = places.body
    sceneFrame = places.sceneFrame
    scene = places.scene()

    if isSideways {
      let usable = places.sceneFrame
      let corner = max(cartridge.maxX - usable.minX, usable.maxX - roundKey.minX)
      let width = min(usable.height * 1.5, usable.width - 2 * corner)
      attachedGameFrame = CGRect(
        x: usable.midX - width / 2, y: usable.midY - width / 1.5 / 2, width: width, height: width / 1.5)
      attachedDockFrame = dockFrame
      attachedRoundKey = roundKey
    } else {
      let middle = (safeArea.top + size.height - safeArea.bottom) / 2
      // Without keys there is always room for the whole width.
      let width = size.width - safeArea.leading - safeArea.trailing
      attachedGameFrame = CGRect(
        x: safeArea.leading, y: middle - width / 1.5 / 2, width: width, height: width / 1.5)
      let (centre, below, unit) = (attachedGameFrame.midX, attachedGameFrame.maxY, width / 393)
      attachedDockFrame = Self.stage(
        at: CGPoint(x: centre - 34 * unit, y: below + 91.2 * unit), scale: 0.6 * unit)
      attachedRoundKey = CGRect(
        centre: CGPoint(x: centre + 96 * unit, y: below + 70.8 * unit), size: roundKey.size)
    }
    attachedCartridge = Self.cartridge(in: attachedDockFrame)
  }

  /// How far the cartridge rises in one lift.
  public func liftPoints(isAttached: Bool) -> CGFloat {
    17 / 260 * (isAttached ? attachedDockFrame : dockFrame).width
  }

  private static func cartridge(in stage: CGRect) -> CGRect {
    let scale = stage.width / 260, reach = max(44, 98 * scale)
    return CGRect(
      x: stage.midX - reach, y: stage.minY + 28 * scale, width: 2 * reach, height: max(46, 124 * scale))
  }

  private static func stage(at floor: CGPoint, scale: CGFloat) -> CGRect {
    CGRect(x: floor.x - 130 * scale, y: floor.y - 148 * scale, width: 260 * scale, height: 196 * scale)
  }
}

extension Double {
  func clamped(to range: ClosedRange<Double>) -> Double { min(max(self, range.lowerBound), range.upperBound) }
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
  /// Where the trace of each of the ten keys leaves it, beside the keys above it.
  var traceStarts: [CGFloat] = []
  /// How far below the cartridge the first trace runs and how far apart they are, in the dock's own size.
  var traceRuns: (first: CGFloat, step: CGFloat) = (0, 0)
  /// How far the body's top is level each way from its middle.
  var level: CGFloat = 0
  var isUpright = true
  /// This screen's size against the approved one.
  var unit: CGFloat = 1
  var sizes = ControllerLayout.allSizes
  var heights: ClosedRange<Double>?

  init(upright size: CGSize, safeArea: Insets, scale: Double, lift: Double) {
    // Dynamic Island safe areas (59–62 pt) include ~10 pt of status-bar padding below the pill.
    let isDynamicIsland = safeArea.leading == 0 && safeArea.trailing == 0
      && safeArea.top >= 59 && safeArea.top <= 68
    let gameTop = isDynamicIsland ? safeArea.top - 10 : safeArea.top
    /// For a layout this wide. `squeeze` goes from 0 to 1 on a short screen: first the dock gives way, and with it the
    /// top row. `room` is what is left for the D-pad.
    func rows(_ width: CGFloat, _ squeeze: CGFloat) -> (
      dockScale: CGFloat, top: CGFloat, row: CGFloat, thumbs: CGFloat, room: CGFloat
    ) {
      let unit = width / 393
      let dockScale = unit * (0.65 - 0.25 * squeeze)
      let row = unit * (1 - squeeze / 4)
      let top = gameTop + width / 1.5 + 199.25 * dockScale
      let thumbs = top + 70.2 * row + max(44, 52 * row) / 2
      return (dockScale, top, row, thumbs, size.height - safeArea.bottom - 2 * unit - max(44, 44 * unit) - thumbs)
    }
    // Room for a D-pad at no less than 65% of its approved size and, on a screen of 375 points or more, for three
    // times the 44 of a direction.
    let least: CGFloat = size.width < 375 ? 0 : 132
    let across = size.width - safeArea.leading - safeArea.trailing
    var (width, squeeze) = (across, CGFloat(0))
    while squeeze < 1 && rows(width, squeeze).room < max(least, 164 * width / 393 * (1 - 0.35 * squeeze)) {
      squeeze += 0.05
    }
    // Then all of it gets narrower. Under 288 points Select's area would be narrower than 44.
    while width > 288 && rows(width, squeeze).room < least { width -= 0.25 }
    let (dockScale, top, row, thumbs, room) = rows(width, squeeze)

    unit = width / 393
    traceRuns = (39.75, 4)
    level = 56 * unit
    let left = safeArea.leading + (across - width) / 2
    let (middle, right) = (left + width / 2, left + width)
    game = CGRect(x: left, y: gameTop, width: width, height: width / 1.5)
    let edge = 14 * unit
    let lowTouch = CGSize(width: 60 * unit, height: max(44, 44 * unit))
    let lowTop = thumbs + room
    let lowKeys = lowTop + lowTouch.height / 2
    let widest = min((width - 2 * edge) / 312, room / 164)
    sizes = Self.sizes(smallest: 66 / (82 * unit), largest: widest / unit)
    let thumb = min(unit * scale.clamped(to: sizes), widest)

    self.dockScale = dockScale
    dock = CGPoint(x: middle, y: game.maxY + 132 * dockScale)
    body = CGRect(
      x: left + 6 * unit, y: top, width: width - 12 * unit, height: size.height - 8 * unit - top)
    let shoulder = top + 38.7 * row
    let shoulderSize = CGSize(width: 104 * unit, height: 34 * row)
    // Their slope doesn't shrink with the row.
    let shoulderTouch = CGSize(width: 120 * unit, height: max(44, 52 * row, 44 * unit))
    let low = CGSize(width: 46 * unit, height: 29 * unit)

    let half = 82 * thumb
    let highest = thumbs + half
    let lowest = lowTop - half
    let approved = min(max(size.height - 193.4 * unit, highest), lowest)
    let y = place(lift, lowest: lowest, approved: approved, highest: highest)
    dpad = Pad(centre: CGPoint(x: left + edge + half, y: y), radius: half)
    arrow = (53 * thumb, 51.9 * thumb)
    let a = CGPoint(x: right - edge - 37 * thumb, y: y - 21 * thumb)
    let b = CGPoint(x: a.x - 74 * thumb, y: y + 15 * thumb)
    let face = CGSize(width: 64 * thumb, height: 58.9 * thumb)
    let faceTouch = CGSize(width: 74 * thumb, height: 74 * thumb)
    keys = [
      Self.area(.a, a, face, faceTouch), Self.area(.b, b, face, faceTouch),
      Self.area(.select, CGPoint(x: middle - 31 * unit, y: lowKeys), low, lowTouch),
      Self.area(.start, CGPoint(x: middle + 31 * unit, y: lowKeys), low, lowTouch),
      Self.area(.r, CGPoint(x: right - 74 * unit, y: shoulder), shoulderSize, shoulderTouch),
      Self.area(.l, CGPoint(x: left + 74 * unit, y: shoulder), shoulderSize, shoulderTouch),
    ]
    let (pad, out) = (dpad.centre.x, half * 0.67)
    traceStarts = [
      a.x + 6 * unit, b.x, middle - 31 * unit, middle + 31 * unit, pad + out, pad - out - 5 * unit, pad - 4 * unit,
      pad + 9 * unit, (a.x + b.x) / 2 + 4 * unit, pad - out * 0.42,
    ]
    let round = max(44, 52 * row)
    roundKey = Self.area(
      [], CGPoint(x: middle, y: top + 70.2 * row), CGSize(width: 42 * row, height: 38.7 * row),
      CGSize(width: round, height: round))
    sceneFrame = CGRect(x: left, y: game.maxY, width: width, height: size.height - game.maxY)
  }

  /// Half of the longest island, which is 125 points on an iPhone 16, and air. The iPhone Air's reaches in the
  /// furthest, and up needs that air beside it.
  private static let camera: CGFloat = 68
  /// How far A's drawn top is above the D-pad's middle, sideways on the approved screen.
  private static let topOfA: CGFloat = 44.45

  /// Standard candy-bar safe areas hold only a centred island and thin Home bar; wider or top/bottom insets shift everything in.
  init(sideways size: CGSize, safeArea: Insets, scale: Double, lift: Double) {
    let isIsland = safeArea.top == 0 && safeArea.bottom <= 21
      && safeArea.leading == safeArea.trailing && safeArea.leading <= 68
    let area = isIsland
      ? CGRect(origin: .zero, size: size)
      : CGRect(
        x: safeArea.leading, y: safeArea.top,
        width: size.width - safeArea.leading - safeArea.trailing,
        height: size.height - safeArea.top - safeArea.bottom)
    let hasCamera = isIsland && safeArea.leading > 0
    unit = area.height / 393
    isUpright = false
    traceRuns = (42.43, 5.486)
    let bottom = area.height - 10 * unit
    let cameraEnd = hasCamera ? area.height / 2 + Self.camera : 0
    // The camera stops the keys from growing. It never makes them smaller than approved.
    sizes = Self.sizes(
      smallest: min(1, 66 / (66.5 * unit)), largest: max(1, (bottom - cameraEnd) / ((66.5 + Self.topOfA) * unit)))
    let thumb = unit * scale.clamped(to: sizes)
    let side = 138 * max(thumb, unit)
    let width = min((area.height - 9 * unit) * 1.5, area.width - 2 * side)
    game = CGRect(centre: area.centre, size: CGSize(width: width, height: width / 1.5))
    // The game hides where it starts to fall.
    level = width / 2 + 10 * unit
    dock = CGPoint(x: area.minX + 80 * unit, y: area.minY + 126 * unit)
    dockScale = 0.4375 * unit
    body = area.insetBy(dx: 6 * unit, dy: 6 * unit)

    let lowBottom = 191.6 * unit + max(44, 44 * unit) / 2
    let half = 66.5 * thumb
    let lowest = bottom - half
    let highest = min(lowest, max(lowBottom + half, cameraEnd + Self.topOfA * thumb))
    let y = area.minY + place(lift, lowest: lowest, approved: lowest, highest: highest)
    dpad = Pad(centre: CGPoint(x: area.minX + 5 * unit + half, y: y), radius: half)
    arrow = (42.6 * thumb, 41.7 * thumb)
    let a = CGPoint(x: area.maxX - 5 * unit - 32.65 * thumb, y: y - 19 * thumb)
    let b = CGPoint(x: a.x - 65.3 * thumb, y: y + 17 * thumb)
    let face = CGSize(width: 55.3 * thumb, height: 50.9 * thumb)
    let faceTouch = CGSize(width: 65.3 * thumb, height: 65.3 * thumb)
    let low = CGSize(width: 44 * unit, height: 27 * unit)
    let lowTouch = CGSize(width: 60 * unit, height: max(44, 44 * unit))
    let shoulder = CGSize(width: 102 * unit, height: 27 * unit)
    let shoulderTouch = CGSize(width: 120 * unit, height: max(44, 50 * unit))
    let (lowY, shoulderY) = (area.minY + 191.6 * unit, area.minY + 44.6 * unit)
    keys = [
      Self.area(.a, a, face, faceTouch), Self.area(.b, b, face, faceTouch),
      Self.area(.select, CGPoint(x: area.minX + 102 * unit, y: lowY), low, lowTouch),
      Self.area(.start, CGPoint(x: area.maxX - 102 * unit, y: lowY), low, lowTouch),
      Self.area(.r, CGPoint(x: area.maxX - 68 * unit, y: shoulderY), shoulder, shoulderTouch),
      Self.area(.l, CGPoint(x: area.minX + 68 * unit, y: shoulderY), shoulder, shoulderTouch),
    ]
    let pad = dpad.centre.x
    traceStarts = [
      a.x, b.x, area.minX + 102 * unit, area.maxX - 97 * unit, pad + half * 0.67 + 5 * unit,
      area.minX + 30 * unit, pad - 5 * unit, pad + 9 * unit, area.maxX - 19 * unit, area.minX + 19 * unit,
    ]
    let round = max(44, 54 * unit)
    roundKey = Self.area(
      [], CGPoint(x: area.maxX - 68 * unit, y: area.minY + 116.7 * unit),
      CGSize(width: 40 * unit, height: 36.8 * unit), CGSize(width: round, height: round))
    sceneFrame = area
  }

  private static func area(_ key: KeySet, _ centre: CGPoint, _ drawn: CGSize, _ touch: CGSize) -> KeyArea {
    KeyArea(key: key, drawn: CGRect(centre: centre, size: drawn), touch: CGRect(centre: centre, size: touch))
  }

  /// From where a direction, a third of the D-pad, gets narrower than 44 points to where the keys no longer fit.
  private static func sizes(smallest: CGFloat, largest: CGFloat) -> ClosedRange<Double> {
    let all = ControllerLayout.allSizes
    let smallest = max(all.lowerBound, min(smallest, largest))
    return smallest...max(smallest, min(largest, all.upperBound))
  }

  /// The way that has more room goes to 0 or to 1. The other way the same change moves the keys as far.
  private mutating func place(_ lift: Double, lowest: CGFloat, approved: CGFloat, highest: CGFloat) -> CGFloat {
    let (down, up) = (lowest - approved, approved - highest)
    guard down + up >= 1 else { return approved }
    let whole = 2 * max(down, up)
    let range = Double(0.5 - down / whole)...Double(0.5 + up / whole)
    heights = range
    return approved - (lift.clamped(to: range) - 0.5) * whole
  }

  /// The same places in the renderer's units.
  func scene() -> ControllerScene {
    let points = 131 * min(max(unit, 0.9), 1.1)
    let halfWidth = Float(sceneFrame.width / points / 2)
    func place(_ point: CGPoint, height: Float = ControllerScene.keyTop) -> SIMD2<Float> {
      ControllerScene.onTable(point, height: height, in: sceneFrame, halfWidth: halfWidth)
    }
    // The table leans away, so what is drawn is lower than it is long.
    let (flat, drawnKeys) = (Self.flat, self.drawnKeys)
    func half(_ size: CGSize) -> SIMD2<Float> {
      SIMD2(Float(size.width / points / 2), Float(size.height / flat / points / 2))
    }
    func key(_ area: KeyArea, corner: CGFloat, angle: Float = 0) -> ControllerScene.Key {
      let half = half(area.drawn.size)
      return .init(
        key: area.key, centre: place(area.drawn.centre), half: half, angle: angle,
        corner: min(half.x, half.y) * Float(corner))
    }
    func arrowKey(_ key: KeySet, _ index: Int) -> ControllerScene.Key {
      let half = Float(arrow.side / points / 2)
      return .init(
        key: key, centre: place(drawnKeys[index].centre), half: SIMD2(half, half), angle: 0, corner: half * 0.42)
    }

    let lean = Float(10 * Double.pi / 180)
    let drawn = [
      key(keys[0], corner: 0.5), key(keys[1], corner: 0.5), key(keys[2], corner: 0.96),
      key(keys[3], corner: 0.96), arrowKey(.right, 4), arrowKey(.left, 5), arrowKey(.up, 6), arrowKey(.down, 7),
      key(keys[4], corner: 0.68, angle: -lean), key(keys[5], corner: 0.68, angle: lean), key(roundKey, corner: 0.98),
    ]

    // Upright the traces are in the table. Sideways the dock stands on the body, and they are in that.
    let inside: Float = isUpright ? 0 : 0.055
    func onTrace(_ x: CGFloat, _ y: CGFloat) -> SIMD2<Float> {
      let point = place(CGPoint(x: x, y: y), height: inside)
      return SIMD2(point.x / (1 + point.y * sin(ControllerScene.tilt) / ControllerScene.eye), point.y)
    }
    var traces = [ControllerScene.Trace](repeating: .init(start: .zero, run: 0, pin: 0), count: 10)
    let starts = traceStarts.enumerated().sorted { $0.element < $1.element }
    let pins = (0..<10).map { dock.x + (CGFloat($0) - 4.5) * 12.8 * dockScale }
    let rightwards = zip(starts, pins).prefix { $0.element < $1 }.count
    for (order, (index, x)) in starts.enumerated() {
      // The outermost run nearest the dock, so none cross.
      let row = CGFloat(order < rightwards ? order : 9 - order)
      let run = dock.y + (traceRuns.first + traceRuns.step * row) * dockScale
      let key = drawnKeys[index]
      let edge = key.midY + (run > key.midY ? 0.35 : -0.35) * key.height
      let end = onTrace(pins[order], run)
      traces[index] = .init(start: onTrace(x, edge), run: end.y, pin: end.x)
    }

    // Its front shows for five points under its top.
    let ends = [body.minY, body.maxY - 5 * unit].map {
      place(CGPoint(x: body.midX, y: $0), height: ControllerScene.bodyTop).y
    }
    // Its sides are drawn straight, so they are as far apart everywhere as where the camera looks.
    let across = Float(body.width / 2 / points) * (1 - ControllerScene.bodyTop * Float(flat) / ControllerScene.eye)
    return ControllerScene(
      keys: drawn, traces: traces, bodyCentre: SIMD2(0, (ends[0] + ends[1]) / 2),
      bodyHalf: SIMD2(across, (ends[0] - ends[1]) / 2), dock: onTrace(dock.x, dock.y + 12 * dockScale),
      bodyCorner: Float(44 * unit / points), halfWidth: halfWidth,
      shoulder: Float(level / points))
  }

  private static let flat = CGFloat(cos(ControllerScene.tilt))

  /// The ten keys in the order of their bits, in points.
  private var drawnKeys: [CGRect] {
    let arrows = [(1, 0), (-1, 0), (0, -1), (0, 1)].map { (x: CGFloat, y: CGFloat) in
      CGRect(
        centre: CGPoint(x: dpad.centre.x + x * arrow.out, y: dpad.centre.y + y * arrow.out * Self.flat),
        size: CGSize(width: arrow.side, height: arrow.side * Self.flat))
    }
    return keys[..<4].map(\.drawn) + arrows + keys[4...].map(\.drawn)
  }
}
