/// Speeds the sound up or slows it down, too little to hear, to keep the ring near its target.
public struct RateControl {
  private let target, limit: Double
  /// What the two clocks' difference has turned out to need, from -1 to 1.
  private var learned = 0.0

  public init(target: Int, limit: Double = 0.005) {
    precondition(target > 0)
    self.target = Double(target)
    self.limit = limit
  }

  /// Ask once a game frame. Above 1 takes sound from the game faster, which lets a full ring drain.
  public mutating func adjustment(filled: Int) -> Double {
    let error = min(max((Double(filled) - target) / target, -1), 1)
    learned = min(max(learned + error * 0.01, -1), 1)
    return 1 + limit * min(max(error + learned, -1), 1)
  }
}
