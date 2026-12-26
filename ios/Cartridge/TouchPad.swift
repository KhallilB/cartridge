import CartridgeKit
import SwiftUI

/// The fingers on the controller, which `ControllerView` draws. It covers the screen.
struct TouchPad: UIViewRepresentable {
  let player: Player
  let layout: ControllerLayout
  /// With a real controller attached, only the round key is left.
  let isAttached: Bool
  let isPlaying: Bool
  let isCartridgeOut: Bool
  let isMenuOpen: Bool
  /// Controls covers the screen, so VoiceOver reaches nothing here.
  let isCovered: Bool

  func makeUIView(context: Context) -> TouchPadView { TouchPadView(player: player) }

  func updateUIView(_ view: TouchPadView, context: Context) {
    view.playOn.cover(isMenuOpen)
    view.show(layout, isAttached: isAttached, isPlaying: isPlaying, isCartridgeOut: isCartridgeOut)
    if isCovered { view.accessibilityElements = [] }
  }
}

final class TouchPadView: UIView {
  private static let names = ["A", "B", "Select", "Start", "Right", "Left", "Up", "Down", "R", "L"]

  private let player: Player
  private var layout: ControllerLayout?
  private var isAttached = false
  private var tracker: TouchTracker?
  /// Fingers that came down while the game was paused.
  fileprivate var playOn = PlayOnFingers()
  private var roundKeyTouch, cartridgeTouch: UITouch?

  init(player: Player) {
    self.player = player
    super.init(frame: .zero)
    isMultipleTouchEnabled = true
  }

  required init?(coder: NSCoder) { nil }

  func show(_ layout: ControllerLayout, isAttached: Bool, isPlaying: Bool, isCartridgeOut: Bool) {
    if layout != self.layout || isAttached != self.isAttached {
      (self.layout, self.isAttached, tracker) = (layout, isAttached, TouchTracker(layout: layout))
      player.haptics.take(roundKey: roundKeyTouch != nil)
      send()
    }
    accessibilityElements = buttons(layout, isPlaying: isPlaying, isCartridgeOut: isCartridgeOut)
  }

  // MARK: Fingers

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
    if isAttached, !player.cartridge.touch() { return }
    if cartridgeTouch == nil, let touch = touches.first(where: { cartridge.contains($0.location(in: self)) }) {
      cartridgeTouch = touch
      player.cartridge.grab(at: touch.location(in: self).y, points: layout?.liftPoints(isAttached: isAttached) ?? 0)
    }
    let onRoundKey = touches.first { roundKey.contains($0.location(in: self)) }
    if let onRoundKey {
      (roundKeyTouch, player.isRoundKeyHeld) = (onRoundKey, true)
      player.cartridge.holdRoundKey(true)
    }
    if player.isPlaying, onRoundKey != nil {
      // Fingers that land with this one must not play on again.
      return player.pause(.person)
    }
    if !player.isPlaying { playOn.began(touches.filter { $0 != cartridgeTouch }.map(\.hash)) }
    if !isAttached {
      for touch in touches { tracker?.began(touch.hash, at: touch.location(in: self)) }
    }
    send()
  }

  override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
    if let touch = cartridgeTouch, touches.contains(touch) { player.cartridge.pull(to: touch.location(in: self).y) }
    for touch in touches { tracker?.moved(touch.hash, to: touch.location(in: self)) }
    send()
  }

  override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
    let isTap = playOn.ended(touches.map(\.hash))
    if let touch = cartridgeTouch, touches.contains(touch) { player.cartridge.letGo() }
    forget(touches)
    if isTap { player.playOn() }
  }

  override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
    for touch in touches { tracker?.ended(touch.hash) }
    let isRoundKeyLeft = roundKeyTouch.map { !touches.contains($0) } ?? false
    // Before the keys are let go below, or that would be felt as the fingers lifting.
    player.haptics.take(leaving: tracker?.keys ?? [], roundKey: isRoundKeyLeft)
    forget(touches)
  }

  private func forget(_ touches: Set<UITouch>) {
    _ = playOn.ended(touches.map(\.hash))
    if let touch = roundKeyTouch, touches.contains(touch) {
      (roundKeyTouch, player.isRoundKeyHeld) = (nil, false)
      player.cartridge.holdRoundKey(false)
    }
    if let touch = cartridgeTouch, touches.contains(touch) {
      cartridgeTouch = nil
      player.cartridge.cancelPull()
    }
    for touch in touches { tracker?.ended(touch.hash) }
    send()
  }

  private func send() {
    let held = tracker?.keys ?? []
    player.press { $0.touch(held, at: CACurrentMediaTime()) }
    // A key has played on already. If it pauses again, these fingers mustn't undo that.
    if player.isPlaying { playOn.forget() }
  }

  private var roundKey: CGRect { (isAttached ? layout?.attachedRoundKey : layout?.roundKey) ?? .null }
  private var cartridge: CGRect { (isAttached ? layout?.attachedCartridge : layout?.cartridge) ?? .null }

  // MARK: Accessibility

  private func buttons(_ layout: ControllerLayout, isPlaying: Bool, isCartridgeOut: Bool) -> [TouchPadButton] {
    let round = button(isPlaying ? "Pause" : "Play on", roundKey)
    // VoiceOver can always reach these two, also while nobody sees them.
    round.activate = { [player] in player.isPlaying ? player.pause(.person) : player.playOn() }
    let cartridge = button("Cartridge", cartridge)
    cartridge.accessibilityValue = isCartridgeOut ? "Out" : "In its dock"
    cartridge.activate = { [player] in player.cartridge.activate() }
    if isAttached { return [cartridge, round] }
    let third = layout.dpad.radius * 2 / 3
    let arrows = zip(4..<8, [(1, 0), (-1, 0), (0, -1), (0, 1)] as [(CGFloat, CGFloat)]).map { index, out in
      let centre = CGPoint(x: layout.dpad.centre.x + out.0 * third, y: layout.dpad.centre.y + out.1 * third)
      return button(
        Self.names[index], CGRect(x: centre.x - third / 2, y: centre.y - third / 2, width: third, height: third))
    }
    let others = layout.keys.map { area in
      button(Self.names[KeySet.names.firstIndex { $0.key == area.key }!], area.touch)
    }
    return arrows + others + [cartridge, round]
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
