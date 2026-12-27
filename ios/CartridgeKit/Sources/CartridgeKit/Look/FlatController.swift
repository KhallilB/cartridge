import CoreGraphics
import Foundation

/// The controller in solid colour, for when the finished one can't be drawn and for Increase Contrast.
/// It has the same shapes in the same places, from the mock-up's `drawFlat`.
public enum FlatController {
  private static let stone = grey(0x17191d), shell = grey(0x1b1f26), line = grey(0x8a94a6)
  private static let light = grey(0xeef1f6), dark = grey(0x0d1016)

  /// Fills the screen. `context` has y pointing down.
  public static func draw(_ stage: ControllerFrames.Stage, held: KeySet, roundKey: Bool, in context: CGContext) {
    context.setFillColor(stone)
    context.fill(CGRect(origin: .zero, size: stage.size))
    if stage.isAttached { return }
    let (layout, scene) = (stage.layout, stage.layout.scene)
    let (film, body) = (colour(stage.scheme.film), colour(stage.scheme.body))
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

    context.setLineWidth(2)
    context.setStrokeColor(film)
    for (index, key) in scene.keys.enumerated() {
      context.setFillColor(isLit[index] ? film : body)
      context.addPath(
        outline(key.centre, key.half, corner: key.corner, angle: key.angle) {
          scene.onScreen($0, in: layout.sceneFrame)
        })
      context.drawPath(using: .fillStroke)
      drawMark(index, key, isLit[index] ? dark : light, in: layout, context)
    }
  }

  /// The body's sides and the traces look straight, not narrowing away.
  private static func straight(_ point: SIMD2<Float>) -> SIMD2<Float> {
    [point.x * (1 + point.y * sin(ControllerScene.tilt) / ControllerScene.eye), point.y]
  }

  private static func drawMark(
    _ index: Int, _ key: ControllerScene.Key, _ colour: CGColor, in layout: ControllerLayout, _ context: CGContext
  ) {
    let cell = CGRect(x: index % 4 * 256, y: index / 4 * 256, width: 256, height: 256)
    guard let mark = ControllerRenderer.marks?.cropping(to: cell) else { return }
    let unit = layout.sceneFrame.width / CGFloat(2 * layout.scene.halfWidth)
    let half = CGFloat(ControllerRenderer.markHalf(index, key.half)) * unit
    let middle = layout.scene.onScreen(key.centre, in: layout.sceneFrame)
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
