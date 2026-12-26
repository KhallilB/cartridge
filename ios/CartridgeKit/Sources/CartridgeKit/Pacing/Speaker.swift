import Synchronization

/// Hands the ring's sound to the speaker. `fill` runs on the speaker's own thread, so it never waits, locks or allocates.
public final class Speaker: Sendable {
  private let ring: SoundRing
  private let isStale = Atomic(false)
  private let isHeard = Atomic(false)
  private let dry = Atomic(0)
  private let full = Atomic(0)

  public init(ring: SoundRing) {
    self.ring = ring
  }

  /// How often the sound ran out while something was playing.
  public var timesDry: Int { dry.load(ordering: .relaxed) }

  /// How often the speaker was given all the game's sound it asked for.
  public var helpings: Int { full.load(ordering: .relaxed) }

  /// Every start goes through here. What waited while nothing was heard is old.
  public func start(_ engine: () throws -> Void) -> Bool {
    isStale.store(true, ordering: .releasing)
    do {
      try engine()
      return true
    } catch {
      return false
    }
  }

  public func fill(_ samples: UnsafeMutableBufferPointer<Int16>) {
    if isStale.exchange(false, ordering: .acquiring) { ring.empty() }
    let filled = ring.read(into: samples) * 2
    let isFull = filled >= samples.count
    if isFull {
      full.add(1, ordering: .relaxed)
    } else {
      samples[filled...].update(repeating: 0)
    }
    if isHeard.exchange(isFull, ordering: .relaxed), !isFull { dry.add(1, ordering: .relaxed) }
  }
}
