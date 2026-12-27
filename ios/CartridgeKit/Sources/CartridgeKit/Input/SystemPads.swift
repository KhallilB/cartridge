#if canImport(GameController)
  import Foundation
  import GameController

  /// The controllers and keyboards iOS knows about.
  @MainActor public final class SystemPads: PadSource {
    private var report: @MainActor (PadEvent) -> Void = { _ in }
    private var seen: [ObjectIdentifier: Int] = [:]
    private var nextId = 0

    nonisolated private static let typedKeys: [(GCKeyCode, KeySet)] = [
      (.keyX, .a), (.keyZ, .b), (.deleteOrBackspace, .select), (.returnOrEnter, .start), (.rightArrow, .right),
      (.leftArrow, .left), (.upArrow, .up), (.downArrow, .down), (.keyS, .r), (.keyA, .l),
    ]

    public init() {}

    public func start(_ report: @escaping @MainActor (PadEvent) -> Void) {
      self.report = report
      // Coming and going is known only from these. A controller that left can stay in the list.
      listen(.GCControllerDidConnect) { [weak self] in ($0 as? GCController).map { self?.arrived($0) } }
      listen(.GCControllerDidDisconnect) { [weak self] in ($0 as? GCController).map { self?.left($0) } }
      listen(.GCKeyboardDidConnect) { [weak self] in ($0 as? GCKeyboard).map { self?.watch($0) } }
      listen(.GCKeyboardDidDisconnect) { [weak self] _ in self?.report(.typed([])) }
      for controller in GCController.controllers() { arrived(controller) }
      if let keyboard = GCKeyboard.coalesced { watch(keyboard) }
    }

    private func listen(_ name: Notification.Name, _ act: @escaping @MainActor (Any?) -> Void) {
      _ = NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { note in
        nonisolated(unsafe) let object = note.object
        MainActor.assumeIsolated { act(object) }
      }
    }

    private func arrived(_ controller: GCController) {
      #if targetEnvironment(simulator)
        // The simulator always lists one, though nothing is plugged in.
        if controller.vendorName == "Gamepad" { return }
      #endif
      guard let gamepad = controller.extendedGamepad, seen[ObjectIdentifier(controller)] == nil else { return }
      let id = nextId
      nextId += 1
      seen[ObjectIdentifier(controller)] = id
      let buttons = Self.buttons(of: gamepad)
      // Otherwise iOS takes a long press of these for itself.
      for element in [gamepad.buttonMenu, gamepad.buttonOptions] { element?.preferredSystemGestureState = .disabled }
      gamepad.valueChangedHandler = { [weak self] _, _ in
        let tell = { MainActor.assumeIsolated { self?.report(.changed(id, Self.state(of: gamepad))) } }
        #if DEBUG || METER
          let age = gamepad.controller?.input.lastEventLatency
          let time = Meter.time(ofEventAged: age, at: ProcessInfo.processInfo.systemUptime)
          if let meter = Meter.shared { return meter.timing(time) { tell() } }
        #endif
        tell()
      }
      let marks = buttons.compactMap { button, input in input.sfSymbolsName.map { (button, $0) } }
      let names = buttons.compactMap { button, input in input.localizedName.map { (button, $0) } }
      let pad = AttachedPad(
        id: id, kind: controller.productCategory, marks: Dictionary(uniqueKeysWithValues: marks),
        names: Dictionary(uniqueKeysWithValues: names), buttons: Set(buttons.map(\.0)))
      report(.arrived(pad))
      report(.changed(id, Self.state(of: gamepad)))
    }

    private func left(_ controller: GCController) {
      controller.extendedGamepad?.valueChangedHandler = nil
      if let id = seen.removeValue(forKey: ObjectIdentifier(controller)) { report(.left(id)) }
    }

    private func watch(_ keyboard: GCKeyboard) {
      keyboard.keyboardInput?.keyChangedHandler = { [weak self] input, _, _, _ in
        let held = Self.typedKeys.filter { input.button(forKeyCode: $0.0)?.isPressed == true }
        MainActor.assumeIsolated { self?.report(.typed(KeySet(held.map(\.1)))) }
      }
    }

    nonisolated private static func buttons(of pad: GCExtendedGamepad) -> [(PadButton, GCControllerButtonInput)] {
      let all: [(PadButton, GCControllerButtonInput?)] = [
        (.south, pad.buttonA), (.east, pad.buttonB), (.west, pad.buttonX), (.north, pad.buttonY),
        (.l1, pad.leftShoulder), (.r1, pad.rightShoulder), (.l2, pad.leftTrigger), (.r2, pad.rightTrigger),
        (.menu, pad.buttonMenu), (.options, pad.buttonOptions),
        (.l3, pad.leftThumbstickButton), (.r3, pad.rightThumbstickButton),
        (.up, pad.dpad.up), (.down, pad.dpad.down), (.left, pad.dpad.left), (.right, pad.dpad.right),
      ]
      return all.compactMap { button, input in input.map { (button, $0) } }
    }

    nonisolated private static func state(of pad: GCExtendedGamepad) -> PadState {
      let pressed = buttons(of: pad).filter { $0.1.isPressed }.map(\.0)
      return PadState(
        pressed: Set(pressed), stick: SIMD2(pad.leftThumbstick.xAxis.value, pad.leftThumbstick.yAxis.value))
    }
  }
#endif
