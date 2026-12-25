/// One number on a spring.
public struct Axis: Equatable, Sendable {
  public private(set) var value, velocity: Double
  public var target: Double
  private let spring: Spring

  public init(_ value: Double, _ spring: Spring) {
    self.value = value
    velocity = 0
    target = value
    self.spring = spring
  }

  public var isMoving: Bool { value != target || velocity != 0 }

  public mutating func place(_ value: Double, velocity: Double = 0) {
    self.value = value
    self.velocity = velocity
  }

  public mutating func kick(_ velocity: Double) {
    self.velocity += velocity
  }

  /// True while moving.
  @discardableResult
  public mutating func step(_ dt: Double, reduced: Bool) -> Bool {
    var state = SpringState(value: value, velocity: velocity)
    let moving = state.step(to: target, spring, dt: dt, reduced: reduced)
    place(state.value, velocity: state.velocity)
    return moving
  }
}
