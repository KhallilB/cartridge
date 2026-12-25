/// Decides when the app's sound starts, stops, and is tried again after a call has taken it.
/// The app does each step it returns. An engine that lost the sound is never trusted again.
public struct SoundPlan: Sendable {
  public enum Step: Equatable, Sendable {
    /// Then call `started`.
    case start(withNewEngine: Bool)
    case pause
    /// Call `secondPassed` in a second.
    case waitASecond
  }

  private var isWanted = false
  private var isRunning = false
  private var needsNewEngine = true
  /// Only one wait at a time, however often the player pauses.
  private var isWaiting = false

  public init() {}

  public mutating func play(_ isOn: Bool) -> Step? {
    isWanted = isOn
    if isOn { return start() }
    isRunning = false
    return .pause
  }

  public mutating func started(_ isStarted: Bool) -> Step? {
    isRunning = isStarted
    return isStarted ? nil : lost()
  }

  /// A call or an alarm took the sound. iOS doesn't always say when it is over, so don't count on `mayStart`.
  public mutating func lost() -> Step? {
    (isRunning, needsNewEngine) = (false, true)
    guard isWanted, !isWaiting else { return nil }
    isWaiting = true
    return .waitASecond
  }

  public mutating func secondPassed() -> Step? {
    isWaiting = false
    return start()
  }

  /// The call is over.
  public mutating func mayStart() -> Step? { start() }

  /// The engine stopped for good, as when headphones come or go, but nothing else has the sound.
  public mutating func engineBroke() -> Step? {
    (isRunning, needsNewEngine) = (false, true)
    return start()
  }

  private mutating func start() -> Step? {
    guard isWanted, !isRunning else { return nil }
    defer { needsNewEngine = false }
    return .start(withNewEngine: needsNewEngine)
  }
}
