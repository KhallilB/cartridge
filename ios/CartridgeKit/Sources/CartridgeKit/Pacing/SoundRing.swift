import Synchronization

/// Sound on its way from the game's thread to the speaker's, as pairs of left and right samples.
/// One thread writes and one reads. Neither ever waits.
public final class SoundRing: @unchecked Sendable {
  private let samples: UnsafeMutablePointer<Int16>
  private let size: Int
  // Pairs written and read since the start. Only the writer moves one, and only the reader the other.
  private let written = Atomic(0)
  private let taken = Atomic(0)
  private let restarts = Atomic(0)

  public init(frames: Int) {
    size = frames
    samples = .allocate(capacity: frames * 2)
    samples.initialize(repeating: 0, count: frames * 2)
  }

  deinit { samples.deallocate() }

  public var capacity: Int { size }

  public var filled: Int {
    // Taken first: written can only grow after it, so this is never below zero.
    let start = taken.load(ordering: .acquiring)
    return min(size, written.load(ordering: .acquiring) - start)
  }

  /// Returns how many pairs fitted.
  public func write(_ input: UnsafeBufferPointer<Int16>) -> Int {
    let end = written.load(ordering: .relaxed)
    let count = min(input.count / 2, size - (end - taken.load(ordering: .acquiring)))
    guard count > 0, let source = input.baseAddress else { return 0 }
    let start = end % size
    let first = min(count, size - start)
    (samples + start * 2).update(from: source, count: first * 2)
    samples.update(from: source + first * 2, count: (count - first) * 2)
    written.store(end + count, ordering: .releasing)
    return count
  }

  /// Returns how many pairs there were.
  public func read(into output: UnsafeMutableBufferPointer<Int16>) -> Int {
    let start = taken.load(ordering: .relaxed)
    let count = min(output.count / 2, written.load(ordering: .acquiring) - start)
    guard count > 0, let target = output.baseAddress else { return 0 }
    let place = start % size
    let first = min(count, size - place)
    target.update(from: samples + place * 2, count: first * 2)
    (target + first * 2).update(from: samples, count: (count - first) * 2)
    taken.store(start + count, ordering: .releasing)
    return count
  }

  /// Forgets what is waiting. Only the reader may ask.
  public func empty() {
    taken.store(written.load(ordering: .acquiring), ordering: .releasing)
  }

  var restartCount: Int { restarts.load(ordering: .acquiring) }

  func markRestart() { restarts.add(1, ordering: .releasing) }
}
