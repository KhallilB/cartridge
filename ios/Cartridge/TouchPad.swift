import CartridgeKit
import SwiftUI

/// The controller drawn flat, and the fingers on it. It covers the screen.
struct TouchPad: UIViewRepresentable {
  let player: Player
  let layout: ControllerLayout
  /// With a real controller attached, only the round key is left.
  let isAttached: Bool
  let isPlaying: Bool

  func makeUIView(context: Context) -> TouchPadView { TouchPadView(player: player) }

  func updateUIView(_ view: TouchPadView, context: Context) {
    view.show(layout, isAttached: isAttached, isPlaying: isPlaying)
  }
}

final class TouchPadView: UIView {
  private static let names = ["A", "B", "Select", "Start", "Right", "Left", "Up", "Down", "R", "L"]
  private static let marks = [
    "A", "B", "minus", "plus", "arrowtriangle.right.fill", "arrowtriangle.left.fill", "arrowtriangle.up.fill",
    "arrowtriangle.down.fill", "R", "L",
  ]

  private let player: Player
  private let colours = Scheme.all[0]
  private let body = CAShapeLayer()
  /// The ten keys in the order of their bits, then the round key.
  private let keys = (0..<11).map { _ in CAShapeLayer() }
  private let labels = (0..<11).map { _ in UILabel() }
  private var layout: ControllerLayout?
  private var isAttached = false
  private var tracker: TouchTracker?
  /// Fingers that came down while the game was paused.
  private var taps: Set<UITouch> = []

  init(player: Player) {
    self.player = player
    super.init(frame: .zero)
    isMultipleTouchEnabled = true
    for layer in [body] + keys { self.layer.addSublayer(layer) }
    labels.forEach(addSubview)
    body.fillColor = colour(colours.deep)
    player.onKeys = { [weak self] in self?.light() }
  }

  required init?(coder: NSCoder) { nil }

  func show(_ layout: ControllerLayout, isAttached: Bool, isPlaying: Bool) {
    if layout != self.layout || isAttached != self.isAttached {
      (self.layout, self.isAttached, tracker) = (layout, isAttached, TouchTracker(layout: layout))
      send()
      draw(layout)
    }
    labels[10].attributedText = Self.mark(isPlaying ? "pause.fill" : "play.fill")
    accessibilityElements = buttons(layout, isPlaying: isPlaying)
    light()
  }

  // MARK: Fingers

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
    if player.isPlaying, touches.contains(where: { roundKey.contains($0.location(in: self)) }) {
      // Fingers that land with this one must not play on again.
      return player.pause(.person)
    }
    if !player.isPlaying { taps.formUnion(touches) }
    if !isAttached {
      for touch in touches { tracker?.began(touch.hash, at: touch.location(in: self)) }
    }
    send()
  }

  override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
    for touch in touches { tracker?.moved(touch.hash, to: touch.location(in: self)) }
    send()
  }

  override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
    let isTap = !taps.isDisjoint(with: touches)
    touchesCancelled(touches, with: event)
    if isTap { player.playOn() }
  }

  override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
    taps.subtract(touches)
    for touch in touches { tracker?.ended(touch.hash) }
    send()
  }

  private func send() {
    let held = tracker?.keys ?? []
    player.press { $0.touch(held, at: CACurrentMediaTime()) }
    // A key has played on already. If it pauses again, these fingers mustn't undo that.
    if player.isPlaying { taps = [] }
  }

  private var roundKey: CGRect { (isAttached ? layout?.attachedRoundKey : layout?.roundKey) ?? .null }

  // MARK: Drawing

  private func light() {
    let held = isAttached ? [] : player.heldKeys
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    for (layer, name) in zip(keys, KeySet.names) {
      layer.fillColor = colour(held.contains(name.key) ? colours.film : colours.body)
    }
    CATransaction.commit()
    NSObject.cancelPreviousPerformRequests(withTarget: self)
    // A quick tap stays down a little longer than its finger, and nothing says when it ends.
    if !held.isEmpty { perform(#selector(lightAgain), with: nil, afterDelay: 0.05) }
  }

  @objc private func lightAgain() { light() }

  private func draw(_ layout: ControllerLayout) {
    let scene = layout.scene
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    body.path = outline(
      scene.bodyCentre, scene.bodyHalf, height: ControllerScene.bodyTop, corner: scene.bodyCorner,
      shoulder: scene.shoulder)
    for (index, key) in scene.keys.enumerated() {
      keys[index].path = outline(key.centre, key.half, corner: key.corner, angle: key.angle)
      labels[index].attributedText = index < 10 ? Self.mark(Self.marks[index]) : nil
      labels[index].textAlignment = .center
      labels[index].frame = keys[index].path?.boundingBoxOfPath ?? .zero
      labels[index].transform = CGAffineTransform(rotationAngle: CGFloat(-key.angle))
    }
    for layer in [body] + keys.dropLast() { layer.isHidden = isAttached }
    for label in labels.dropLast() { label.isHidden = isAttached }
    if isAttached {
      labels[10].frame = roundKey
      keys[10].path = CGPath(ellipseIn: roundKey.insetBy(dx: 5, dy: 5), transform: nil)
    }
    keys[10].fillColor = colour(colours.body)
    CATransaction.commit()
  }

  /// A rounded shape `height` above the scene's table. Beyond `shoulder`, its top falls at 10°.
  private func outline(
    _ centre: SIMD2<Float>, _ half: SIMD2<Float>, height: Float = ControllerScene.keyTop, corner: Float,
    angle: Float = 0, shoulder: Float = .infinity
  ) -> CGPath {
    let points = (0..<36).map { step in
      let turn = Float(step / 9 * 90) + Float(step % 9) * 90 / 8
      let round = SIMD2(cos(turn * .pi / 180), sin(turn * .pi / 180))
      let side = SIMD2<Float>(step / 9 % 3 == 0 ? 1 : -1, step < 18 ? 1 : -1)
      var point = side * (half - corner) + corner * round
      if step < 18 { point.y -= max(0, abs(point.x) - shoulder) * tan(10 * .pi / 180) }
      let turned = SIMD2(
        point.x * cos(angle) - point.y * sin(angle), point.x * sin(angle) + point.y * cos(angle))
      return layout!.scene.onScreen(centre + turned, height: height, in: layout!.sceneFrame)
    }
    let path = CGMutablePath()
    path.addLines(between: points)
    path.closeSubpath()
    return path
  }

  private func colour(_ linear: SIMD3<Float>) -> CGColor {
    let parts = [linear.x, linear.y, linear.z, 1].map(CGFloat.init)
    return CGColor(colorSpace: CGColorSpace(name: CGColorSpace.linearSRGB)!, components: parts)!
  }

  private static func mark(_ name: String) -> NSAttributedString {
    let font = UIFont.systemFont(ofSize: 17, weight: .bold)
    guard let image = UIImage(systemName: name, withConfiguration: UIImage.SymbolConfiguration(font: font)) else {
      return NSAttributedString(string: name, attributes: [.font: font, .foregroundColor: UIColor.white])
    }
    return NSAttributedString(attachment: NSTextAttachment(image: image.withTintColor(.white)))
  }

  // MARK: Accessibility

  private func buttons(_ layout: ControllerLayout, isPlaying: Bool) -> [UIAccessibilityElement] {
    let round = button(isPlaying ? "Pause" : "Play on", roundKey)
    if isAttached { return [round] }
    let third = layout.dpad.radius * 2 / 3
    let arrows = zip(4..<8, [(1, 0), (-1, 0), (0, -1), (0, 1)] as [(CGFloat, CGFloat)]).map { index, out in
      let centre = CGPoint(x: layout.dpad.centre.x + out.0 * third, y: layout.dpad.centre.y + out.1 * third)
      return button(
        Self.names[index], CGRect(x: centre.x - third / 2, y: centre.y - third / 2, width: third, height: third))
    }
    let others = layout.keys.map { area in
      button(Self.names[KeySet.names.firstIndex { $0.key == area.key }!], area.touch)
    }
    return arrows + others + [round]
  }

  private func button(_ name: String, _ frame: CGRect) -> UIAccessibilityElement {
    let button = UIAccessibilityElement(accessibilityContainer: self)
    button.accessibilityLabel = name
    button.accessibilityTraits = .button
    button.accessibilityFrameInContainerSpace = frame
    return button
  }
}
