/// Says when to follow the screen: while the game plays, and after it until the last picture is up.
/// Never while the app is away.
public struct ScreenWatch: Sendable {
  public var isPlaying = false { didSet { wake() } }
  public var isInFront = false { didSet { wake() } }
  /// Refreshes in a row with nothing new to draw.
  private var idle = 0

  public init() {}

  public var isOn: Bool { isInFront && (isPlaying || idle <= 30) }

  /// There is something to draw again.
  public mutating func wake() { idle = 0 }

  public mutating func refreshed(drew: Bool) { idle = drew ? 0 : idle + 1 }
}
