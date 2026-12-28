/// What a hand can do with the cartridge.
public enum CartridgeMove: Equatable, Sendable {
  /// Where a finger holds it: 0 is in its dock, and 1 is where it stands when it is out.
  case drag(lift: Double)
  case drop
  /// A call, or leaving the app: it goes back where it was.
  case cancel
  case tap, pressIn, pullOut
}

/// Where the cartridge stands. The drawn one is played, and the app decides with another that isn't.
public struct CartridgeSeat: Equatable, Sendable {
  /// Past this share of the way in, the cartridge goes in by itself.
  private static let catches = 0.6
  /// As high as a finger can stretch it.
  static let highest = 2.25

  /// 1 is out and 2 is in.
  var place = Axis(2, .land)
  /// Where it goes when nobody holds it.
  private var restsAt = 2.0
  private var isInHand = false
  private var mustKnock = false

  public init() {}

  public var isOut: Bool { restsAt == 1 }
  public var lift: Double { 2 - place.value }
  /// High enough that letting go would leave it out.
  public var isUp: Bool { place.value - 1 <= Self.catches }
  /// In its dock with nobody holding it, once it has arrived.
  public var isHome: Bool { !isInHand && restsAt == 2 && place.value >= 1.98 }

  public mutating func take(_ move: CartridgeMove) {
    switch move {
    case .drag(let lift):
      (isInHand, mustKnock) = (true, false)
      place.place(2 - min(max(lift, 0), Self.highest))
      place.target = place.value
    case .drop: if isInHand { letGo(to: isUp ? 1 : 2) }
    case .cancel: if isInHand { letGo(to: restsAt) }
    case .tap: if isOut { letGo(to: 2) }
    case .pressIn: letGo(to: 2)
    case .pullOut: letGo(to: 1)
    }
  }

  private mutating func letGo(to place: Double) {
    isInHand = false
    restsAt = place
    self.place.target = place
    // Too close to home, it only slides in.
    mustKnock = place == 2 && (mustKnock || self.place.value < 1.85)
  }

  /// Goes to its place without the journey, for one that isn't played. Its knock waits until the drawn one is home.
  public mutating func settle() {
    if !isInHand { place = Axis(restsAt, .land) }
  }

  /// True once for each time it comes home with a knock.
  mutating func knocks() -> Bool {
    guard mustKnock, place.value >= 1.98 else { return false }
    mustKnock = false
    return true
  }
}
