import CryptoKit
import Foundation
import Observation

public enum PauseReason: Equatable, Sendable {
  case person, tray, controllerLeft, leftApp
}

/// One game being played, with its save and its place kept on the phone.
/// Times are seconds on one clock, the screen's.
@MainActor @Observable public final class GameSession {
  public enum State: Equatable, Sendable {
    case playing
    case paused(PauseReason)
  }

  /// Something the player should know.
  public enum Notice: Equatable, Sendable {
    case saveSetAside, momentSetAside, notKept
  }

  public private(set) var state = State.paused(.leftApp)
  public private(set) var notice: Notice?

  /// The screen, a controller and a keyboard write here.
  @ObservationIgnored public var input = InputMixer() {
    didSet {
      if input.actions.contains(.tray) { pause(.tray) }
      send()
    }
  }

  /// 1, 2 or 4. A held button for fast play comes first.
  public var speed = 1 {
    didSet {
      if ![1, 2, 4].contains(speed) { speed = oldValue }
      send()
    }
  }

  /// Only for the speaker's thread. Already at its rate, 48,000 pairs a second.
  public nonisolated let sound: SoundRing
  private nonisolated let loop: GameLoop
  private let files: SaveFiles
  private let gameSHA256: Data

  /// Opens the game where it was left, paused. `clock` is for tests with made-up games.
  public init(game: Data, files: SaveFiles, clock: Int64? = nil) throws {
    self.files = files
    gameSHA256 = Data(SHA256.hash(data: game))
    var kept = try files.load(gameSHA256: gameSHA256)
    let core = try Self.open(game, &kept, files: files, clock: clock)
    if kept.momentSetAside { notice = .momentSetAside }
    if kept.saveSetAside { notice = .saveSetAside }
    loop = GameLoop(core: core)
    sound = loop.sound
  }

  isolated deinit { loop.finish() }

  /// Off the main actor's hands, so the game's thread can have it.
  private nonisolated static func open(
    _ game: Data, _ kept: inout SaveFiles.Loaded, files: SaveFiles, clock: Int64?
  ) throws -> sending GameCore {
    let core = try GameCore(game: game, clock: clock)
    var save = kept.save
    // A moment without a save would blank the chip, so a save on the phone comes first.
    if let moment = kept.moment, !moment.save.isEmpty || save == nil {
      do {
        try core.resume(moment)
        // A moment holds no picture. Play one frame for it, then go back.
        core.run(keys: [])
        try core.resume(moment)
        return core
      } catch {
        try files.setMomentAside()
        kept.momentSetAside = true
        if !moment.save.isEmpty { save = moment.save }
      }
    }
    if let save { try core.install(save: save) }
    return core
  }

  public func resume() {
    guard state != .playing else { return }
    input.holdUntilReleased()
    state = .playing
    loop.start()
  }

  /// The first reason stays until the game goes on.
  public func pause(_ reason: PauseReason) {
    guard state == .playing else { return }
    state = .paused(reason)
    loop.stop()
    input.holdUntilReleased()
    send()
  }

  public func dismissNotice() { notice = nil }

  /// Pauses, lets go of every key and returns once the save and the moment are on disk.
  public func leaveForeground() {
    pause(.leftApp)
    input.holdUntilReleased()
    do {
      try keep()
    } catch {
      notice = .notKept
    }
  }

  private func keep() throws {
    let (state, save) = try loop.withCore { (try $0.saveState(), $0.save) }
    let moment = Moment(
      gameSHA256: gameSHA256, mgbaCommit: GameCore.emulatorCommit, stateVersion: GameCore.stateVersion,
      save: save ?? Data(), state: state)
    // The moment first. It holds the save too, so stopping in between loses nothing.
    let momentKept = Result { try files.write(moment: moment) }
    if let save { try files.write(save: save) }
    if case .failure(let failure) = momentKept {
      // An older moment would bring back an older save.
      if save != nil { try files.removeMoment() }
      throw failure
    }
  }

  private func send() {
    let (input, speed) = (input, speed)
    loop.change { ($0.input, $0.speed) = (input, speed) }
  }

  /// How many frames the game has played since it opened.
  public nonisolated var framesPlayed: Int { loop.framesPlayed }

  /// Tell it every refresh of the screen, from the drawing thread.
  public nonisolated func screenRefreshed(at time: Double, interval: Double) {
    loop.refreshed(at: time, interval: interval)
  }

  /// The newest finished picture: 240 × 160 pixels of red, green, blue and 255. Only from the drawing thread.
  public nonisolated func withNewestPicture(_ body: (UnsafeRawBufferPointer) -> Void) {
    loop.pictures.withNewest(body)
  }
}
