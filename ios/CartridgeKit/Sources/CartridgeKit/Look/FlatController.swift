import CoreGraphics
import Foundation

/// The controller in solid colour, for when the finished one can't be drawn and for Increase Contrast.
/// It has the same shapes in the same places, from the mock-up's `drawFlat`.
public enum FlatController {
  private static let stone = grey(0x17191d), shell = grey(0x1b1f26), line = grey(0x8a94a6)
  private static let light = grey(0xeef1f6), dark = grey(0x0d1016)

  /// Fills the screen. `context` has y pointing down. `seat` is where the cartridge stands, as in a `ControllerPose`.
  public static func draw(
    _ stage: ControllerFrames.Stage, held: KeySet, roundKey: Bool, seat: Float = 2, in context: CGContext
  ) {
    context.setFillColor(stone)
    context.fill(CGRect(origin: .zero, size: stage.size))
    let (layout, scene) = (stage.layout, stage.layout.scene)
    if !stage.isAttached && !layout.isSideways {
      context.setFillColor(CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 1))
      context.fill(CGRect(x: layout.gameFrame.minX, y: 0, width: layout.gameFrame.width, height: layout.gameFrame.maxY))
    }
    if stage.isAttached {
      guard stage.isDockShown else { return }
      drawDock(stage, layout.attachedDockFrame, seat: seat, context)
      let key = scene.keys[10]
      let lone = ControllerScene.Key(key: [], centre: layout.loneKey, half: key.half, angle: 0, corner: key.corner)
      return draw(lone, 10, height: 0.19, isLit: roundKey, stage, context)
    }
    let film = colour(stage.scheme.film)
    let isLit = KeySet.names.map { held.contains($0.key) } + [roundKey]

    context.setLineWidth(2)
    context.setStrokeColor(line)
    context.setFillColor(shell)
    context.addPath(
      outline(scene.bodyCentre, scene.bodyHalf, corner: scene.bodyCorner, shoulder: scene.shoulder) {
        scene.onScreen(straight($0), height: ControllerScene.bodyTop, in: layout.sceneFrame)
      })
    context.drawPath(using: .fillStroke)

    for (trace, isLit) in zip(scene.traces, isLit) {
      let turns = [trace.start, [trace.start.x, trace.run], [trace.pin, trace.run], [trace.pin, scene.dock.y]].map(straight)
      context.setLineWidth(isLit ? 2.4 : 1)
      context.setStrokeColor(isLit ? film : line.copy(alpha: 0.4)!)
      context.addLines(between: turns.map { scene.onScreen($0, height: 0, in: layout.sceneFrame) })
      context.strokePath()
    }

    for (index, key) in scene.keys.enumerated() {
      draw(key, index, height: ControllerScene.keyTop, isLit: isLit[index], stage, context)
    }
    drawDock(stage, layout.dockFrame, seat: seat, context)
  }

  private static func draw(
    _ key: ControllerScene.Key, _ index: Int, height: Float, isLit: Bool, _ stage: ControllerFrames.Stage,
    _ context: CGContext
  ) {
    let film = colour(stage.scheme.film), layout = stage.layout
    context.setLineWidth(2)
    context.setStrokeColor(film)
    context.setFillColor(isLit ? film : colour(stage.scheme.body))
    context.addPath(
      outline(key.centre, key.half, corner: key.corner, angle: key.angle) {
        layout.scene.onScreen($0, height: height, in: layout.sceneFrame)
      })
    context.drawPath(using: .fillStroke)
    drawMark(index, key, height: height, isLit ? dark : light, in: layout, context)
  }

  /// In the dock's own size, 260 to the stage's width, with 0, 0 in the middle of its floor.
  private static func drawDock(_ stage: ControllerFrames.Stage, _ frame: CGRect, seat: Float, _ context: CGContext) {
    let (film, metal) = (colour(stage.scheme.film), colour(stage.scheme.metal))
    context.saveGState()
    context.translateBy(x: frame.midX, y: frame.minY + 148 * frame.width / 260)
    context.scaleBy(x: frame.width / 260, y: frame.width / 260)

    // The cartridge, down to the dock's floor.
    context.saveGState()
    context.clip(to: CGRect(x: -130, y: -148, width: 260, height: 148))
    context.translateBy(x: 0, y: -43 - 17 * CGFloat(2 - seat))
    let right: [CGPoint] = [
      .init(x: 56, y: -62), .init(x: 96, y: -55), .init(x: 96, y: 42), .init(x: 72, y: 42), .init(x: 72, y: 62),
    ]
    let left = right.reversed().map { CGPoint(x: -$0.x, y: $0.y) }
    context.addLines(between: right + left)
    context.closePath()
    context.setFillColor(colour(stage.scheme.body))
    context.setStrokeColor(film)
    context.setLineWidth(2.5)
    context.drawPath(using: .fillStroke)
    let pane = CGRect(x: -58.5, y: -55, width: 117, height: 78)
    context.setFillColor(dark)
    context.fill(pane)
    if let picture = stage.window?.image {
      // Pictures are drawn with y pointing up.
      context.saveGState()
      context.scaleBy(x: 1, y: -1)
      context.draw(picture, in: CGRect(x: pane.minX, y: -pane.maxY, width: pane.width, height: pane.height))
      context.restoreGState()
    }
    context.setFillColor(colour(stage.scheme.ridges[1]))
    context.fill([CGRect(x: -91.6, y: -52, width: 20.6, height: 13), CGRect(x: 71, y: -52, width: 20.6, height: 13)])
    context.setFillColor(metal)
    context.fill(cells.map { CGRect(x: $0 - 1.35, y: 47, width: 2.7, height: 10) })
    context.restoreGState()

    context.setFillColor(grey(0x2a2e37))
    context.setStrokeColor(grey(0x454b57))
    context.setLineWidth(1)
    func add(_ box: CGRect, corner: CGFloat) {
      context.addPath(CGPath(roundedRect: box, cornerWidth: corner, cornerHeight: corner, transform: nil))
    }
    for x in [-123.0, 99] { add(CGRect(x: x, y: -31, width: 24, height: 44), corner: 4) }
    context.fillPath()
    add(CGRect(x: -123, y: 0, width: 246, height: 30), corner: 6)
    context.drawPath(using: .fillStroke)
    context.setFillColor(seat > 1.98 ? film : grey(0x14161a))
    context.fill(cells.map { CGRect(x: $0 - 1.5, y: 17, width: 3, height: 3) })
    context.restoreGState()
  }

  /// The middles of the contacts, and of the lamps under them.
  private static let cells: [CGFloat] = (0..<13).flatMap { place in
    let x = 6.75 + 4.5 * CGFloat(place)
    return [x, -x]
  }

  /// The body's sides and the traces look straight, not narrowing away.
  private static func straight(_ point: SIMD2<Float>) -> SIMD2<Float> {
    [point.x * (1 + point.y * sin(ControllerScene.tilt) / ControllerScene.eye), point.y]
  }

  private static func drawMark(
    _ index: Int, _ key: ControllerScene.Key, height: Float, _ colour: CGColor, in layout: ControllerLayout,
    _ context: CGContext
  ) {
    let cell = CGRect(x: index % 4 * 256, y: index / 4 * 256, width: 256, height: 256)
    guard let mark = ControllerRenderer.marks?.cropping(to: cell) else { return }
    let unit = layout.sceneFrame.width / CGFloat(2 * layout.scene.halfWidth)
    let half = CGFloat(ControllerRenderer.markHalf(index, key.half)) * unit
    let middle = layout.scene.onScreen(key.centre, height: height, in: layout.sceneFrame)
    context.saveGState()
    context.translateBy(x: middle.x, y: middle.y)
    // Pictures are drawn with y pointing up.
    context.scaleBy(x: 1, y: -1)
    context.rotate(by: CGFloat(key.angle))
    let place = CGRect(x: -half, y: -half, width: 2 * half, height: 2 * half)
    context.clip(to: place, mask: mark)
    context.setFillColor(colour)
    context.fill(place)
    context.restoreGState()
  }

  /// A rounded shape. Beyond `shoulder`, its top falls at 10°.
  private static func outline(
    _ centre: SIMD2<Float>, _ half: SIMD2<Float>, corner: Float, angle: Float = 0, shoulder: Float = .infinity,
    onScreen: (SIMD2<Float>) -> CGPoint
  ) -> CGPath {
    let points = (0..<36).map { step in
      let turn = Float(step / 9 * 90) + Float(step % 9) * 90 / 8
      let round = SIMD2(cos(turn * .pi / 180), sin(turn * .pi / 180))
      let side = SIMD2<Float>(step / 9 % 3 == 0 ? 1 : -1, step < 18 ? 1 : -1)
      var point = side * (half - corner) + corner * round
      if step < 18 { point.y -= max(0, abs(point.x) - shoulder) * tan(10 * .pi / 180) }
      let turned = SIMD2(
        point.x * cos(angle) - point.y * sin(angle), point.x * sin(angle) + point.y * cos(angle))
      return onScreen(centre + turned)
    }
    let path = CGMutablePath()
    path.addLines(between: points)
    path.closeSubpath()
    return path
  }

  private static func colour(_ linear: SIMD3<Float>) -> CGColor {
    let parts = [linear.x, linear.y, linear.z, 1].map(CGFloat.init)
    return CGColor(colorSpace: CGColorSpace(name: CGColorSpace.linearSRGB)!, components: parts)!
  }

  private static func grey(_ hex: Int) -> CGColor {
    let parts = [hex >> 16, hex >> 8 & 255, hex & 255].map { CGFloat($0) / 255 }
    return CGColor(srgbRed: parts[0], green: parts[1], blue: parts[2], alpha: 1)
  }
}
