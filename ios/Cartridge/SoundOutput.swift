import AVFAudio
import CartridgeKit
import Synchronization

/// Plays the game's sound. Starting can take a while, so all but the speaker's own thread runs on `queue`.
nonisolated final class SoundOutput: @unchecked Sendable {
  /// What the speaker's thread shares. It never waits, locks or allocates.
  private final class Speaker: Sendable {
    let isStale = Atomic(false)
    let isHeard = Atomic(false)
    let timesDry = Atomic(0)
    let helpings = Atomic(0)
  }

  private let ring: SoundRing
  private let speaker = Speaker()
  private let queue = DispatchQueue(label: "Sound", qos: .userInitiated)
  private var engine: AVAudioEngine?
  private var plan = SoundPlan()
  /// Set as it is made.
  private var observers: [any NSObjectProtocol] = []

  #if DEBUG
    /// For the tests.
    static let alive = Atomic(0)
  #endif

  init(ring: SoundRing) {
    self.ring = ring
    #if DEBUG
      Self.alive.add(1, ordering: .relaxed)
    #endif
    listen(.AVAudioEngineConfigurationChange) { output, _ in
      // An engine that still runs has already followed the change.
      output.engine?.isRunning == false ? output.plan.engineBroke() : nil
    }
    listen(AVAudioSession.interruptionNotification) { output, type in
      type == .began ? output.plan.lost() : output.plan.engineBroke()
    }
    listen(AVAudioSession.mediaServicesWereResetNotification) { output, _ in output.plan.engineBroke() }
  }

  deinit {
    observers.forEach(NotificationCenter.default.removeObserver)
    #if DEBUG
      Self.alive.subtract(1, ordering: .relaxed)
    #endif
  }

  func play(_ isOn: Bool) {
    queue.async { [self] in follow(plan.play(isOn)) }
  }

  /// How often the sound ran out while something was playing.
  var timesDry: Int { speaker.timesDry.load(ordering: .relaxed) }

  /// How often the speaker was given all the game's sound it asked for.
  var helpings: Int { speaker.helpings.load(ordering: .relaxed) }

  private func listen(
    _ name: Notification.Name,
    _ next: @escaping @Sendable (SoundOutput, AVAudioSession.InterruptionType?) -> SoundPlan.Step?
  ) {
    let centre = NotificationCenter.default
    let observer = centre.addObserver(forName: name, object: nil, queue: nil) { [weak self] note in
      let type = (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt)
        .flatMap(AVAudioSession.InterruptionType.init)
      self?.queue.async { [weak self] in
        if let self { follow(next(self, type)) }
      }
    }
    observers.append(observer)
  }

  private func follow(_ step: SoundPlan.Step?) {
    switch step {
    case .start(let withNewEngine):
      if withNewEngine {
        engine?.stop()
        engine = makeEngine()
      }
      follow(plan.started(start()))
    case .pause: engine?.pause()
    case .waitASecond:
      queue.asyncAfter(deadline: .now() + 1) { [weak self] in
        if let self { follow(plan.secondPassed()) }
      }
    case nil: break
    }
  }

  private func start() -> Bool {
    // What waited while nothing was heard is old.
    speaker.isStale.store(true, ordering: .releasing)
    do {
      // Quiet when the phone is set to silent, and beside the player's own music.
      try AVAudioSession.sharedInstance().setCategory(.ambient)
      try AVAudioSession.sharedInstance().setActive(true)
      try engine?.start()
      return true
    } catch {
      return false
    }
  }

  private func makeEngine() -> AVAudioEngine {
    let engine = AVAudioEngine()
    let format = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 48_000, channels: 2, interleaved: true)!
    let source = AVAudioSourceNode(format: format) { @Sendable [ring, speaker] _, _, count, list in
      let samples = UnsafeMutableBufferPointer<Int16>(UnsafeMutableAudioBufferListPointer(list)[0])
      if speaker.isStale.exchange(false, ordering: .acquiring) { ring.empty() }
      let filled = ring.read(into: samples) * 2
      let isFull = filled >= Int(count) * 2
      if isFull {
        speaker.helpings.add(1, ordering: .relaxed)
      } else {
        samples[filled...].update(repeating: 0)
      }
      if speaker.isHeard.exchange(isFull, ordering: .relaxed), !isFull { speaker.timesDry.add(1, ordering: .relaxed) }
      return noErr
    }
    engine.attach(source)
    engine.connect(source, to: engine.mainMixerNode, format: AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 2))
    return engine
  }
}
