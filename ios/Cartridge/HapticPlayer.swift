import CartridgeKit
import CoreHaptics
import QuartzCore

/// Plays taps from a queue of its own, the only place that starts the engine or waits for it.
/// A phone without haptics, or one that is busy, just stays still.
nonisolated final class HapticPlayer: @unchecked Sendable {
  private let queue = DispatchQueue(label: "Haptics", qos: .userInteractive)

  // Only the queue uses these.
  private var engine: CHHapticEngine?
  private var players: [Haptics.Tap: any CHHapticPatternPlayer] = [:]
  private var isRunning = false

  func play(_ tap: Haptics.Tap) {
    let asked = CACurrentMediaTime()
    queue.async { [self] in
      guard CHHapticEngine.capabilitiesForHardware().supportsHaptics else { return }
      // The next tap tries again with a new engine.
      do { try start(tap, asked: asked) } catch { forget() }
    }
  }

  private func start(_ tap: Haptics.Tap, asked: Double) throws {
    dispatchPrecondition(condition: .onQueue(queue))
    let engine = try engine ?? make()
    self.engine = engine
    if !isRunning { try engine.start() }
    isRunning = true
    let player = try players[tap] ?? engine.makePlayer(with: Self.pattern(tap))
    players[tap] = player
    guard Haptics.isStillFelt(asked: asked, now: CACurrentMediaTime()) else { return }
    try player.start(atTime: CHHapticTimeImmediate)
  }

  private func make() throws -> CHHapticEngine {
    let engine = try CHHapticEngine()
    // The game's sound has its own way out, and without this one the engine starts sooner.
    engine.playsHapticsOnly = true
    engine.isAutoShutdownEnabled = true
    // iOS calls these from a thread of its own. After a reset the players no longer work.
    engine.stoppedHandler = { [weak self] _ in self?.queue.async { [weak self] in self?.isRunning = false } }
    engine.resetHandler = { [weak self] in self?.queue.async { [weak self] in self?.forget() } }
    return engine
  }

  private func forget() { (engine, players, isRunning) = (nil, [:], false) }

  private static func pattern(_ tap: Haptics.Tap) throws -> CHHapticPattern {
    let strength = [
      CHHapticEventParameter(parameterID: .hapticIntensity, value: tap.intensity),
      CHHapticEventParameter(parameterID: .hapticSharpness, value: tap.sharpness),
    ]
    return try CHHapticPattern(
      events: [CHHapticEvent(eventType: .hapticTransient, parameters: strength, relativeTime: 0)], parameters: [])
  }
}
