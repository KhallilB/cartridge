import CoreGraphics
import Foundation

/// One finger on the cartridge. It pulls 2.2 times as far as the first lift, then as far as the cartridge rises.
/// Above two lifts the cartridge only stretches, as on a rubber band.
public struct CartridgePull: Equatable, Sendable {
  private static let slack: CGFloat = 5
  private static let firstLift = 2.2

  /// In points. `offset` is how far a finger from the dock would have come by the start.
  private let start, points, offset: CGFloat
  /// It is more than a tap.
  public private(set) var isMoved = false

  /// `points` is how far the cartridge rises in one lift.
  public init(at y: CGFloat, lift: Double, points: CGFloat) {
    (start, self.points) = (y, points)
    let lift = min(max(lift, 0), 2)
    offset = (lift <= 1 ? lift * Self.firstLift : Self.firstLift + lift - 1) * points
  }

  /// How high the cartridge is now, in lifts. Nil while it may still be a tap.
  public mutating func move(to y: CGFloat) -> Double? {
    if !isMoved, abs(y - start) < Self.slack { return nil }
    isMoved = true
    let way = (offset + start - y) / points
    let lift = way <= Self.firstLift ? way / Self.firstLift : 1 + way - Self.firstLift
    return lift > 2 ? 2 + (CartridgeSeat.highest - 2) * (1 - exp(-2 * (lift - 2))) : max(lift, 0)
  }
}
