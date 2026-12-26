import Foundation

/// The desktop's four springs, from `src/ui/springs.ts`.
public enum Spring: String, CaseIterable, Sendable {
  case press, arrive, land, settle

  public var frequency: Double {
    switch self {
    case .press: 40.25
    case .arrive: 29.25
    case .land: 26.75
    case .settle: 13.25
    }
  }

  /// Always under 1, so a spring overshoots a little.
  public var damping: Double {
    switch self {
    case .press: 0.69
    case .arrive: 0.835
    case .land: 0.795
    case .settle: 0.93
    }
  }
}

public struct SpringState: Equatable, Sendable {
  public var value, velocity: Double
  /// Seconds. A longer wait between two pictures counts as this long.
  static let longestStep = 0.1

  public init(value: Double, velocity: Double = 0) {
    self.value = value
    self.velocity = velocity
  }

  /// Exact for any step up to 0.1 s, so the frame rate changes nothing. True while moving.
  public mutating func step(to target: Double, _ spring: Spring, dt: Double, reduced: Bool) -> Bool {
    let time = min(max(dt, 0), Self.longestStep)
    if !reduced && time == 0 { return value != target || velocity != 0 }

    let (frequency, damping) = (spring.frequency, spring.damping)
    let away = value - target
    let swing = frequency * sqrt(1 - damping * damping)
    let decay = exp(-damping * frequency * time)
    let (cosine, sine) = (cos(swing * time), sin(swing * time))
    let push = (velocity + damping * frequency * away) / swing
    let left = decay * (away * cosine + push * sine)
    let speed =
      decay
      * ((push * swing - damping * frequency * away) * cosine
        - (away * swing + damping * frequency * push) * sine)

    if reduced || (abs(left) <= 1e-4 && abs(speed) <= 1e-4) {
      self = SpringState(value: target)
      return false
    }
    self = SpringState(value: target + left, velocity: speed)
    return true
  }
}
