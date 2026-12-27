import Observation

/// One controller, as the app shows it.
public struct AttachedPad: Equatable, Identifiable, Sendable {
  public let id: Int
  /// The same for every controller of this kind. Buttons are remembered under it.
  public let kind: String
  /// The symbol for each button, after any swap in iOS Settings.
  public let marks: [PadButton: String]

  /// Each button's own name, as the controller has it.
  public let names: [PadButton: String]

  /// The buttons it has. Some controllers lack Options or a stick's click.
  public let buttons: Set<PadButton>

  public init(
    id: Int, kind: String, marks: [PadButton: String] = [:], names: [PadButton: String] = [:],
    buttons: Set<PadButton> = Set(PadButton.allCases)
  ) {
    self.buttons = buttons
    self.id = id
    self.kind = kind
    self.marks = marks
    self.names = names
  }
}

public enum PadEvent: Equatable, Sendable {
  case arrived(AttachedPad)
  case changed(Int, PadState)
  case left(Int)
  case typed(KeySet)
}

/// Where controllers come from: iOS, or a test.
@MainActor public protocol PadSource: AnyObject {
  /// Reports what is there already, then every change.
  func start(_ report: @escaping @MainActor (PadEvent) -> Void)
}

/// Follows the controller in use: the one that arrived last.
@MainActor @Observable public final class ControllerWatcher {
  /// Every controller here, newest last.
  public private(set) var pads: [AttachedPad] = []
  public var active: AttachedPad? { pads.last }

  /// The buttons of the one in use, or nil when there is none.
  @ObservationIgnored public var onState: (PadState?) -> Void = { _ in }
  @ObservationIgnored public var onTyped: (KeySet) -> Void = { _ in }
  /// The controller in use has gone. Comes after `onState`.
  @ObservationIgnored public var onLeft: () -> Void = {}

  @ObservationIgnored private let source: any PadSource
  @ObservationIgnored private var states: [Int: PadState] = [:]

  public init(source: any PadSource) {
    self.source = source
  }

  /// Set the handlers first.
  public func start() {
    source.start { [weak self] in self?.take($0) }
  }

  private func take(_ event: PadEvent) {
    switch event {
    case .arrived(let pad):
      pads.removeAll { $0.id == pad.id }
      pads.append(pad)
      onState(states[pad.id] ?? PadState())
    case .changed(let id, let state):
      states[id] = state
      if active?.id == id { onState(state) }
    case .left(let id):
      let wasActive = active?.id == id
      pads.removeAll { $0.id == id }
      states[id] = nil
      guard wasActive else { return }
      onState(active.map { states[$0.id] ?? PadState() })
      onLeft()
    case .typed(let keys): onTyped(keys)
    }
  }
}
