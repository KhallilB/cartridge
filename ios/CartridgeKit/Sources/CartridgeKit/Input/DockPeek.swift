/// How long the dock and the round key stay up beside a real controller. A finger anywhere brings them up.
public struct DockPeek: Equatable, Sendable {
  public static let seconds = 3.0

  private var until: Double?
  private var isHeld = false

  public init() {}

  /// A finger came down anywhere. False if they weren't there, and then it must do nothing else.
  public mutating func touch(at time: Double) -> Bool {
    defer { until = time + Self.seconds }
    return isShown(at: time)
  }

  /// Whether something keeps them there.
  public mutating func hold(_ isHeld: Bool, at time: Double) {
    if self.isHeld && !isHeld { until = time + Self.seconds }
    self.isHeld = isHeld
  }

  public func isShown(at time: Double) -> Bool { isHeld || time < until ?? time }

  /// When they go by themselves.
  public var hidesAt: Double? { isHeld ? nil : until }
}
