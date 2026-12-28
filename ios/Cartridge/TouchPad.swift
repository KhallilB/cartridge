import CartridgeKit
import SwiftUI

/// The fingers on the controller, which `ControllerView` draws. It covers the screen.
struct TouchPad: UIViewRepresentable {
  let player: Player
  let layout: ControllerLayout
  /// With a real controller attached, only the round key is left.
  let isAttached: Bool
  let isPlaying: Bool
  let isMenuOpen: Bool
  /// Controls covers the screen, so VoiceOver reaches nothing here.
  let isCovered: Bool

  func makeUIView(context: Context) -> TouchPadView { TouchPadView(player: player) }

  func updateUIView(_ view: TouchPadView, context: Context) {
    view.playOn.cover(isMenuOpen)
    view.show(layout, isAttached: isAttached, isPlaying: isPlaying)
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

  func show(_ layout: ControllerLayout, isAttached: Bool, isPlaying: Bool) {
    if layout != self.layout || isAttached != self.isAttached {
      (self.layout, self.isAttached, tracker, cartridgeTouch) = (layout, isAttached, TouchTracker(layout: layout), nil)
      player.haptics.take(roundKey: roundKeyTouch != nil)
      send()
    }
    accessibilityElements = elements(layout, isPlaying: isPlaying)
  }

  // MARK: Fingers

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
    timing(event) { began(touches) }
  }

  private func began(_ touches: Set<UITouch>) {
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

  /// For the meter, which times a press from here.
  private func timing(_ event: UIEvent?, _ act: () -> Void) {
    #if DEBUG || METER
      if let meter = Meter.shared { return meter.timing(event?.timestamp, act) }
    #endif
    act()
  }

  override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
    timing(event) {
      if let touch = cartridgeTouch, touches.contains(touch) { player.cartridge.pull(to: touch.location(in: self).y) }
      for touch in touches { tracker?.moved(touch.hash, to: touch.location(in: self)) }
      send()
    }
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

  // Made once, or VoiceOver would lose its place at every change.
  private lazy var round = TouchPadButton("Pause", in: self)
  private lazy var cartridgeButton: TouchPadButton = {
    let (button, cartridge) = (TouchPadButton("Cartridge", in: self), player.cartridge)
    button.activate = cartridge.activate
    button.value = { cartridge.isOut ? "Out" : "In its dock" }
    button.action = { cartridge.isOut ? ("Press in", cartridge.pressIn) : ("Pull out", cartridge.pullOut) }
    return button
  }()
  private lazy var keys = zip(Self.names, KeySet.names).map { button($0, for: $1.key) }
  /// Where a thumb slides as it does without VoiceOver. The four directions lie on it, for all who go by name.
  private lazy var dpad: UIAccessibilityElement = {
    let pad = UIAccessibilityElement(accessibilityContainer: self)
    pad.accessibilityLabel = "D-pad"
    pad.accessibilityTraits = .allowsDirectInteraction
    pad.accessibilityDirectTouchOptions = .silentOnTouch
    pad.accessibilityRespondsToUserInteraction = false
    return pad
  }()

  private func button(_ name: String, for key: KeySet) -> TouchPadButton {
    let button = TouchPadButton(name, in: self)
    let isHeld = { [player] in player.heldKeys.contains(key) }
    button.activate = { [player] in player.tap(key) }
    button.value = { isHeld() ? "Held" : nil }
    button.action = { [player] in
      let held = isHeld()
      return (held ? "Let go" : "Hold", { player.keep(key, !held) })
    }
    return button
  }

  private func elements(_ layout: ControllerLayout, isPlaying: Bool) -> [UIAccessibilityElement] {
    // VoiceOver can always reach these two, also while nobody sees them.
    round.accessibilityLabel = isPlaying ? "Pause" : "Play on"
    round.activate = { [player] in player.isPlaying ? player.pause(.person) : player.playOn() }
    round.accessibilityFrameInContainerSpace = roundKey
    cartridgeButton.accessibilityFrameInContainerSpace = cartridge
    if isAttached { return [cartridgeButton, round] }

    let (centre, radius) = (layout.dpad.centre, layout.dpad.radius), third = radius * 2 / 3
    dpad.accessibilityFrameInContainerSpace = CGRect(
      x: centre.x - radius, y: centre.y - radius, width: radius * 2, height: radius * 2)
    let arrows = zip(4..<8, [(1, 0), (-1, 0), (0, -1), (0, 1)] as [(CGFloat, CGFloat)]).map { index, out in
      keys[index].accessibilityFrameInContainerSpace = CGRect(
        x: centre.x + (out.0 - 0.5) * third, y: centre.y + (out.1 - 0.5) * third, width: third, height: third)
      return keys[index]
    }
    let others = layout.keys.map { area in
      let key = keys[KeySet.names.firstIndex { $0.key == area.key }!]
      key.accessibilityFrameInContainerSpace = area.touch
      return key
    }
    return [dpad] + arrows + others + [cartridgeButton, round]
  }

  /// Under a finger the whole D-pad comes before its four directions.
  override func accessibilityHitTest(_ point: CGPoint, event: UIEvent?) -> Any? {
    let isOnPad = accessibilityElements?.contains { $0 as? UIAccessibilityElement === dpad } == true
    if isOnPad, dpad.accessibilityFrameInContainerSpace.contains(point) { return dpad }
    return super.accessibilityHitTest(point, event: event)
  }
}

/// A button that VoiceOver, Switch Control, Voice Control and Full Keyboard Access know by the same name.
private final class TouchPadButton: UIAccessibilityElement {
  var activate: @MainActor () -> Void = {}
  // Asked each time, as keys go down and up without a word to iOS.
  var value: () -> String? = { nil }
  var action: () -> (name: String, run: @MainActor () -> Void)? = { nil }

  init(_ name: String, in view: UIView) {
    super.init(accessibilityContainer: view)
    accessibilityLabel = name
    accessibilityTraits = .button
  }

  override var accessibilityValue: String? {
    get { value() }
    set {}
  }

  override var accessibilityCustomActions: [UIAccessibilityCustomAction]? {
    get {
      action().map { action in
        [UIAccessibilityCustomAction(name: action.name) { _ in
          action.run()
          return true
        }]
      }
    }
    set {}
  }

  override func accessibilityActivate() -> Bool {
    activate()
    return true
  }
}
