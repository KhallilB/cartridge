import CartridgeKit
import SwiftUI

/// The fingers on the controller, which `ControllerView` draws. It covers the screen.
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

  private let player: Player
  private var layout: ControllerLayout?
  private var isAttached = false
  private var tracker: TouchTracker?
  /// Fingers that came down while the game was paused.
  private var taps: Set<UITouch> = []
  private var roundKeyTouch: UITouch?

  init(player: Player) {
    self.player = player
    super.init(frame: .zero)
    isMultipleTouchEnabled = true
  }

  required init?(coder: NSCoder) { nil }

  func show(_ layout: ControllerLayout, isAttached: Bool, isPlaying: Bool) {
    if layout != self.layout || isAttached != self.isAttached {
      (self.layout, self.isAttached, tracker) = (layout, isAttached, TouchTracker(layout: layout))
      send()
    }
    accessibilityElements = buttons(layout, isPlaying: isPlaying)
  }

  // MARK: Fingers

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
    if isAttached, !player.cartridge.touch() { return }
    let onRoundKey = touches.first { roundKey.contains($0.location(in: self)) }
    if let onRoundKey {
      (roundKeyTouch, player.isRoundKeyHeld) = (onRoundKey, true)
      player.cartridge.hold(true)
    }
    if player.isPlaying, onRoundKey != nil {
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
    if let touch = roundKeyTouch, touches.contains(touch) {
      (roundKeyTouch, player.isRoundKeyHeld) = (nil, false)
      player.cartridge.hold(false)
    }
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

  // MARK: Accessibility

  private func buttons(_ layout: ControllerLayout, isPlaying: Bool) -> [TouchPadButton] {
    let round = button(isPlaying ? "Pause" : "Play on", roundKey)
    // VoiceOver can always reach it, also while nobody sees it.
    round.activate = { [player] in player.isPlaying ? player.pause(.person) : player.playOn() }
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

  private func button(_ name: String, _ frame: CGRect) -> TouchPadButton {
    let button = TouchPadButton(accessibilityContainer: self)
    button.accessibilityLabel = name
    button.accessibilityTraits = .button
    button.accessibilityFrameInContainerSpace = frame
    return button
  }
}

private final class TouchPadButton: UIAccessibilityElement {
  /// Without this, VoiceOver taps it as a finger would.
  var activate: (() -> Void)?

  override func accessibilityActivate() -> Bool {
    activate?()
    return activate != nil
  }
}
