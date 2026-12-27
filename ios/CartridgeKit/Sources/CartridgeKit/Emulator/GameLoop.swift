import Dispatch
import Foundation
import Synchronization

/// Runs a game on a thread of its own, some frames at each screen refresh.
final class GameLoop: Sendable {
  /// What the loop is told.
  struct Orders {
    var input = InputMixer()
    var speed = 1
    var isRunning = false
    fileprivate var refresh: (time: Double, interval: Double)?
    fileprivate var isOver = false
    #if DEBUG || METER
      /// The oldest press that no frame has had yet.
      var pressedAt: Double?
    #endif

    mutating func refreshed(at time: Double, interval: Double) {
      refresh = (time, interval)
    }

    mutating func take() -> Orders {
      let snapshot = self
      refresh = nil
      #if DEBUG || METER
        if snapshot.refresh != nil && snapshot.isRunning { pressedAt = nil }
      #endif
      return snapshot
    }

    #if DEBUG || METER
      mutating func restore(press: Double) {
        // Keeps the earlier unplayed press when another arrived before due == 0 returned.
        if isRunning { pressedAt = press }
      }
    #endif
  }

  /// Everything a frame changes.
  private struct Machine {
    let core: GameCore
    var pacer = FramePacer()
    var sound: SoundMaker
    var look: @Sendable (GameCore) -> Void = { _ in }
    var framesSinceLook = 0
  }

  /// Two seconds of play between two looks at the save. Fast play looks as often in frames, so sooner by the clock.
  private static let framesBetweenLooks = 120

  let pictures = PictureBoxes()
  let sound: SoundRing
  private let orders = Mutex(Orders())
  private let machine: Mutex<Machine>
  private let isDue = DispatchSemaphore(value: 0)
  private let played = Atomic(0)
  #if DEBUG || METER
    /// Another one only in tests, before the game starts.
    nonisolated(unsafe) var meter = Meter.shared
  #endif

  init(core: sending GameCore) {
    let ring = SoundRing(frames: SoundMaker.ringSize)
    sound = ring
    let pictures = self.pictures
    core.withPixels { pictures.put($0, frame: 0) }
    machine = Mutex(Machine(core: core, sound: SoundMaker(ring: ring)))
    let thread = Thread { [self] in run() }
    thread.name = "Game"
    thread.qualityOfService = .userInteractive
    thread.start()
  }

  var framesPlayed: Int { played.load(ordering: .acquiring) }

  func change(_ body: (inout Orders) -> Void) {
    orders.withLock { body(&$0) }
  }

  func refreshed(at time: Double, interval: Double) {
    change { $0.refreshed(at: time, interval: interval) }
    isDue.signal()
  }

  /// Ends the thread.
  func finish() {
    change { $0.isOver = true }
    isDue.signal()
  }

  /// `look` is called on the game's thread, between frames, after every two seconds' worth of them.
  func start(look: @escaping @Sendable (GameCore) -> Void) {
    machine.withLock {
      $0.look = look
      $0.pacer = FramePacer()
      $0.sound.startAgain()
    }
    change {
      $0.refresh = nil
      $0.isRunning = true
    }
  }

  /// No frame is running when this returns, and none starts until `start`.
  func stop() {
    change { $0.isRunning = false }
    machine.withLock { _ in }
    #if DEBUG || METER
      change { $0.pressedAt = nil }
      meter?.count { $0.stop() }
    #endif
  }

  /// Uses the game between frames.
  func withCore<R: Sendable>(_ body: (GameCore) throws -> R) rethrows -> R {
    try machine.withLock { try body($0.core) }
  }

  private func run() {
    while true {
      isDue.wait()
      if step() { return }
    }
  }

  /// Runs one queued wakeup; returns true once finished.
  @discardableResult func step() -> Bool {
    machine.withLock { machine in
      // Read with the machine in hand, so a stop is never missed.
      let now = orders.withLock { $0.take() }
      if let refresh = now.refresh, now.isRunning { play(now, refresh, on: &machine) }
      return now.isOver
    }
  }

  private func play(_ orders: Orders, _ refresh: (time: Double, interval: Double), on machine: inout Machine) {
    var input = orders.input
    let speed = input.actions.contains(.fast) ? 4 : orders.speed
    #if DEBUG || METER
      // Fast play skips pictures and drops its sound, so it isn't measured.
      meter?.count { if speed == 1 { $0.start() } else { $0.stop() } }
    #endif
    let due = machine.pacer.framesDue(at: refresh.time, refreshInterval: refresh.interval, speed: speed)
    guard due > 0 else {
      #if DEBUG || METER
        if let press = orders.pressedAt { change { $0.restore(press: press) } }
      #endif
      return
    }
    #if DEBUG || METER
      if let press = orders.pressedAt { meter?.count { $0.played(press: press, frame: framesPlayed + 1) } }
    #endif
    let keys = input.keys(at: refresh.time)
    for _ in 0..<due {
      machine.core.run(keys: keys)
      machine.sound.take(from: machine.core, isHeard: speed == 1, gameRate: machine.pacer.gameRate)
    }
    let frame = UInt64(framesPlayed + due)
    machine.core.withPixels { pictures.put($0, frame: frame) }
    machine.framesSinceLook += due
    if machine.framesSinceLook >= Self.framesBetweenLooks {
      machine.framesSinceLook = 0
      machine.look(machine.core)
    }
    played.add(due, ordering: .releasing)
  }
}
