/// Takes each frame's sound from the game and leaves it in the ring at the speaker's rate.
struct SoundMaker {
  private static let perFrame = 48_000 / FramePacer.hardwareRate
  /// Two and a half frames: enough for the speaker's largest helping.
  private static let target = Int(2.5 * perFrame)
  /// Room for a slow screen, where several frames come at once.
  static let ringSize = Int(8 * perFrame)

  private let ring: SoundRing
  private var seenRestarts = 0
  private var resampler = Resampler()
  private var control = RateControl(target: target)
  private var fromGame = [Int16](repeating: 0, count: 8192)
  private var forSpeaker = [Int16](repeating: 0, count: 8192)
  private let silence = [Int16](repeating: 0, count: target * 2)

  init(ring: SoundRing) {
    self.ring = ring
  }

  mutating func startAgain() {
    seenRestarts = ring.restartCount
    resampler = Resampler()
    control = RateControl(target: Self.target)
  }

  /// Sound that isn't heard is thrown away, so none of it plays later.
  mutating func take(from core: GameCore, isHeard: Bool, gameRate: Double) {
    let pairs = fromGame.withUnsafeMutableBufferPointer { core.readSound(into: $0) }
    guard isHeard else { return startAgain() }
    if ring.restartCount != seenRestarts { startAgain() }
    // Empty means the sound is starting, or was held up. Silence first, so it doesn't run out again at once.
    if ring.filled == 0 { _ = silence.withUnsafeBufferPointer { ring.write($0) } }
    let ratio = gameRate / FramePacer.hardwareRate * control.adjustment(filled: ring.filled)
    let made = fromGame.withUnsafeBufferPointer { game in
      forSpeaker.withUnsafeMutableBufferPointer { speaker in
        resampler.process(UnsafeBufferPointer(rebasing: game.prefix(pairs * 2)), ratio: ratio, into: speaker)
      }
    }
    _ = forSpeaker.withUnsafeBufferPointer { ring.write(UnsafeBufferPointer(rebasing: $0.prefix(made * 2))) }
  }
}
