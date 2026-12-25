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
  }

  private let ring: SoundRing
  private let speaker = Speaker()
  private let queue = DispatchQueue(label: "Sound", qos: .userInitiated)
  private var engine = AVAudioEngine()
  private var isWanted = false

  init(ring: SoundRing) {
    self.ring = ring
    connect()
    listen(.AVAudioEngineConfigurationChange) { $0.startAgain() }
    listen(AVAudioSession.interruptionNotification) { $0.startAgain() }
    listen(AVAudioSession.mediaServicesWereResetNotification) {
      $0.engine.stop()
      $0.startAgain()
    }
  }

  func play(_ isOn: Bool) {
    queue.async { [self] in
      isWanted = isOn
      if isOn { start() } else { engine.pause() }
    }
  }

  /// How often the sound ran out while something was playing.
  var timesDry: Int { speaker.timesDry.load(ordering: .relaxed) }

  private func listen(_ name: Notification.Name, _ act: @escaping @Sendable (SoundOutput) -> Void) {
    _ = NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { [weak self] note in
      let interruption = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
      guard let self, interruption != AVAudioSession.InterruptionType.began.rawValue else { return }
      queue.async { act(self) }
    }
  }

  /// After a call or a change of headphones the old engine may have stopped for good, so make another.
  private func startAgain() {
    guard isWanted, !engine.isRunning else { return }
    engine.stop()
    engine = AVAudioEngine()
    connect()
    start()
  }

  private func start() {
    guard isWanted, !engine.isRunning else { return }
    // What waited while nothing was heard is old.
    speaker.isStale.store(true, ordering: .releasing)
    do {
      // Quiet when the phone is set to silent, and beside the player's own music.
      try AVAudioSession.sharedInstance().setCategory(.ambient)
      try AVAudioSession.sharedInstance().setActive(true)
      try engine.start()
    } catch {
      // During a call it can't start, and iOS doesn't always say when the call is over.
      queue.asyncAfter(deadline: .now() + 1) { [weak self] in self?.startAgain() }
    }
  }

  private func connect() {
    let format = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 48_000, channels: 2, interleaved: true)!
    let source = AVAudioSourceNode(format: format) { @Sendable [ring, speaker] _, _, count, list in
      let samples = UnsafeMutableBufferPointer<Int16>(UnsafeMutableAudioBufferListPointer(list)[0])
      if speaker.isStale.exchange(false, ordering: .acquiring) { ring.empty() }
      let filled = ring.read(into: samples) * 2
      let isFull = filled >= Int(count) * 2
      if !isFull { samples[filled...].update(repeating: 0) }
      if speaker.isHeard.exchange(isFull, ordering: .relaxed), !isFull { speaker.timesDry.add(1, ordering: .relaxed) }
      return noErr
    }
    engine.attach(source)
    engine.connect(source, to: engine.mainMixerNode, format: AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 2))
  }
}
