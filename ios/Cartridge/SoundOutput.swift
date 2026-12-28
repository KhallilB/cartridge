import AVFAudio
import CartridgeKit
import Synchronization

/// Plays the game's sound. Starting can take a while, so all but the speaker's own thread runs on `queue`.
nonisolated final class SoundOutput: @unchecked Sendable {
  private let speaker: Speaker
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
    speaker = Speaker(ring: ring)
    #if DEBUG
      Self.alive.add(1, ordering: .relaxed)
    #endif
    listen(.AVAudioEngineConfigurationChange) { output, note in
      guard let engine = output.engine, note.object == ObjectIdentifier(engine) else { return nil }
      return output.plan.engineBroke()
    }
    listen(AVAudioSession.routeChangeNotification) { output, note in
      switch note.routeReason {
      case .newDeviceAvailable, .oldDeviceUnavailable, .override,
        .wakeFromSleep, .noSuitableRouteForCategory, .routeConfigurationChange:
        return output.plan.engineBroke()
      default: return nil
      }
    }
    listen(AVAudioSession.interruptionNotification) { output, note in
      note.interruption == .began ? output.plan.lost() : output.plan.engineBroke()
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

  var timesDry: Int { speaker.timesDry }
  var helpings: Int { speaker.helpings }

  private struct Note: Sendable {
    let object: ObjectIdentifier?
    let interruption: AVAudioSession.InterruptionType?
    let routeReason: AVAudioSession.RouteChangeReason?
  }

  private func listen(
    _ name: Notification.Name,
    _ next: @escaping @Sendable (SoundOutput, Note) -> SoundPlan.Step?
  ) {
    let centre = NotificationCenter.default
    let observer = centre.addObserver(forName: name, object: nil, queue: nil) { [weak self] note in
      let info = Note(
        object: (note.object as? AVAudioEngine).map(ObjectIdentifier.init),
        interruption: (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt)
          .flatMap(AVAudioSession.InterruptionType.init),
        routeReason: (note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt)
          .flatMap(AVAudioSession.RouteChangeReason.init))
      self?.queue.async { [weak self] in
        if let self { follow(next(self, info)) }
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
    speaker.start {
      // Quiet when the phone is set to silent, and beside the player's own music.
      try AVAudioSession.sharedInstance().setCategory(.ambient)
      try AVAudioSession.sharedInstance().setActive(true)
      try engine?.start()
    }
  }

  private func makeEngine() -> AVAudioEngine {
    let engine = AVAudioEngine()
    let format = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 48_000, channels: 2, interleaved: true)!
    let source = AVAudioSourceNode(format: format) { @Sendable [speaker] _, _, _, list in
      speaker.fill(UnsafeMutableBufferPointer<Int16>(UnsafeMutableAudioBufferListPointer(list)[0]))
      return noErr
    }
    engine.attach(source)
    engine.connect(source, to: engine.mainMixerNode, format: AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 2))
    return engine
  }
}
