import Foundation

/// Which keys the fingers on the screen hold.
public struct TouchTracker {
  /// What a finger landed on, which it keeps until it lifts.
  private enum Hold {
    case dpad, key(KeyArea), face(a: CGRect, b: CGRect)
  }

  private let layout: ControllerLayout
  private var fingers: [Int: (hold: Hold, keys: KeySet)] = [:]
  /// Points from the D-pad's middle where it does nothing.
  private static let deadSpot: CGFloat = 9
  /// How far outside its key a finger still holds it.
  private static let room: CGFloat = 12

  public init(layout: ControllerLayout) {
    self.layout = layout
  }

  public var keys: KeySet {
    fingers.values.reduce(into: KeySet()) { $0.formUnion($1.keys) }
  }

  public mutating func began(_ id: Int, at place: CGPoint) {
    guard let hold = hold(at: place) else { return }
    fingers[id] = (hold, keys(for: hold, at: place))
  }

  /// A finger off its key presses nothing until it comes back. Only the D-pad follows one that strays.
  /// A finger that landed on nothing, or was forgotten, stays nothing.
  public mutating func moved(_ id: Int, to place: CGPoint) {
    guard let hold = fingers[id]?.hold else { return }
    fingers[id] = (hold, keys(for: hold, at: place))
  }

  public mutating func ended(_ id: Int) {
    fingers[id] = nil
  }

  public mutating func releaseAll() {
    fingers = [:]
  }

  private func hold(at place: CGPoint) -> Hold? {
    let dpad = layout.dpad
    if max(abs(place.x - dpad.centre.x), abs(place.y - dpad.centre.y)) < dpad.radius { return .dpad }
    guard let area = layout.keys.first(where: { $0.touch.contains(place) }) else { return nil }
    guard area.key == .a || area.key == .b else { return .key(area) }
    func touch(_ key: KeySet) -> CGRect { layout.keys.first { $0.key == key }?.touch ?? .null }
    return .face(a: touch(.a), b: touch(.b))
  }

  private func keys(for hold: Hold, at place: CGPoint) -> KeySet {
    switch hold {
    case .dpad: directions(at: place)
    case .key(let area): isNear(area.touch, place) ? area.key : []
    case .face(let a, let b): isNear(a, place) || isNear(b, place) ? faceKeys(a, b, at: place) : []
    }
  }

  private func isNear(_ area: CGRect, _ place: CGPoint) -> Bool {
    area.insetBy(dx: -Self.room, dy: -Self.room).contains(place)
  }

  /// Eight equal directions around the middle.
  private func directions(at place: CGPoint) -> KeySet {
    let (x, y) = (place.x - layout.dpad.centre.x, layout.dpad.centre.y - place.y)
    guard hypot(x, y) > Self.deadSpot else { return [] }
    let eighths: [KeySet] = [
      .right, [.right, .up], .up, [.up, .left], .left, [.left, .down], .down, [.down, .right],
    ]
    let eighth = Int((atan2(y, x) / (.pi / 4)).rounded())
    return eighths[(eighth + 8) % 8]
  }

  /// A and B meet halfway, and a thumb close to that line presses both.
  private func faceKeys(_ a: CGRect, _ b: CGRect, at place: CGPoint) -> KeySet {
    let (a, b) = (a.midX, b.midX)
    let fromSplit = place.x - (a + b) / 2
    if abs(fromSplit) <= (a - b) / 8 { return [.a, .b] }
    return fromSplit > 0 ? .a : .b
  }
}
