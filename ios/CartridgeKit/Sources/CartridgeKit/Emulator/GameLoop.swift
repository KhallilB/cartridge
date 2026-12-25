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
  }

  /// Everything a frame changes.
  private struct Machine {
    let core: GameCore
    var pacer = FramePacer()
    var sound: SoundMaker
    var look: @Sendable (GameCore) -> Void = { _ in }
    var lastRefresh: Double?
    var playedSinceLook = 0.0
  }

  /// Seconds of play between two looks at the save, as on the desktop.
  private static let lookEvery = 2.0

  let pictures = PictureBoxes()
  let sound: SoundRing
  private let orders = Mutex(Orders())
  private let machine: Mutex<Machine>
  private let isDue = DispatchSemaphore(value: 0)
  private let played = Atomic(0)

  init(core: sending GameCore) {
    let ring = SoundRing(frames: SoundMaker.ringSize)
    sound = ring
    core.withPixels(pictures.put)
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
    change { $0.refresh = (time, interval) }
    isDue.signal()
  }

  /// Ends the thread.
  func finish() {
    change { $0.isOver = true }
    isDue.signal()
  }

  /// `look` is called on the game's thread, between frames, every two seconds of play.
  func start(look: @escaping @Sendable (GameCore) -> Void) {
    machine.withLock {
      $0.look = look
      $0.lastRefresh = nil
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
  }

  /// Uses the game between frames.
  func withCore<R: Sendable>(_ body: (GameCore) throws -> R) rethrows -> R {
    try machine.withLock { try body($0.core) }
  }

  private func run() {
    while true {
      isDue.wait()
      let isOver = machine.withLock { machine in
        // Read with the machine in hand, so a stop is never missed.
        let now = orders.withLock { orders in
          defer { orders.refresh = nil }
          return orders
        }
        if let refresh = now.refresh, now.isRunning { play(now, refresh, on: &machine) }
        return now.isOver
      }
      if isOver { return }
    }
  }

  private func play(_ orders: Orders, _ refresh: (time: Double, interval: Double), on machine: inout Machine) {
    var input = orders.input
    let speed = input.actions.contains(.fast) ? 4 : orders.speed
    let due = machine.pacer.framesDue(at: refresh.time, refreshInterval: refresh.interval, speed: speed)
    guard due > 0 else { return }
    let keys = input.keys(at: refresh.time)
    for _ in 0..<due {
      machine.core.run(keys: keys)
      machine.sound.take(from: machine.core, isHeard: speed == 1, gameRate: machine.pacer.gameRate)
    }
    machine.core.withPixels(pictures.put)
    machine.playedSinceLook += refresh.time - (machine.lastRefresh ?? refresh.time)
    machine.lastRefresh = refresh.time
    if machine.playedSinceLook >= Self.lookEvery {
      machine.playedSinceLook = 0
      machine.look(machine.core)
    }
    played.add(due, ordering: .releasing)
  }
}
