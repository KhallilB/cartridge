/// Turns screen refreshes into game frames.
public struct FramePacer {
  /// How many frames a second the game makes on its own hardware.
  public static let hardwareRate = 59.7275

  /// 60 while the screen gives 60 or 120, so no frame repeats, or else the hardware's own rate.
  public private(set) var gameRate = 60.0
  private var lastTime: Double?
  /// The part of a frame still owed.
  private var owed = 0.0

  public init() {}

  /// 1 on a screen that gives 60 Hz and 2 at 120. Nil at any other rate.
  static func refreshesPerFrame(_ interval: Double) -> Double? {
    let exact = 1 / (60 * interval)
    return [1, 2].first { abs(exact - $0) < 0.02 * $0 }
  }

  /// How many game frames to run for this refresh: usually 0 or 1, and never above 4 × `speed`.
  public mutating func framesDue(at time: Double, refreshInterval: Double, speed: Int) -> Int {
    guard refreshInterval > 0 else { return 0 }
    // Refresh times shake a little, so count whole refreshes.
    let refreshes = lastTime.map { max(0, ((time - $0) / refreshInterval).rounded()) } ?? 1
    if refreshes == 0 { return 0 }
    lastTime = time

    let perFrame = Self.refreshesPerFrame(refreshInterval)
    gameRate = perFrame == nil ? Self.hardwareRate : 60
    let framesEach = perFrame.map { 1 / $0 } ?? refreshInterval * gameRate

    let limit = 4 * speed
    owed += refreshes * framesEach * Double(speed)
    guard owed < Double(limit) + 1 else {
      // After a stall the game goes on from where it was, and doesn't race to catch up.
      owed = 0
      return limit
    }
    let due = Int(owed + 1e-9)
    owed = max(0, owed - Double(due))
    return due
  }
}
