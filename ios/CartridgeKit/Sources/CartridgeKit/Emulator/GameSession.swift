import CryptoKit
import Foundation
import Observation

public enum PauseReason: Equatable, Sendable {
  case person, tray, controllerLeft, leftApp
  /// The cartridge is out of its dock.
  case out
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
  /// The most serious one not dismissed yet.
  public var notice: Notice? { notices.first }
  /// All of those, the most serious first.
  public private(set) var notices: [Notice] = []

  /// The screen, a controller and a keyboard write here.
  @ObservationIgnored public var input = InputMixer() {
    didSet {
      if input.actions.contains(.tray) { pause(.tray) }
      send(after: oldValue)
      onInput(input)
    }
  }

  /// Told of every change to `input`, after the game.
  @ObservationIgnored public var onInput: (InputMixer) -> Void = { _ in }

  /// 1, 2 or 4. A held button for fast play comes first.
  public var speed = 1 {
    didSet {
      if ![1, 2, 4].contains(speed) { speed = oldValue }
      send()
    }
  }

  /// Only for the speaker's thread. Already at its rate, 48,000 pairs a second.
  public nonisolated let sound: SoundRing
  /// The game as it was when it was opened, for the cartridge's window. Nil when it starts from its beginning.
  public let window: WindowPicture?
  nonisolated let loop: GameLoop
  private let keeper: SaveKeeper
  private let gameSHA256: Data

  /// Opens the game where it was left, paused. With `startsAgain`, it starts from its newest save instead.
  /// `undismissed` and `wasSaveWhole` are from the session before it. `clock` and `queue` are for tests.
  public init(
    game: Data, files: SaveFiles, startsAgain: Bool = false, undismissed: [Notice] = [],
    wasSaveWhole: Bool = true, clock: Int64? = nil,
    savesOn queue: DispatchQueue = DispatchQueue(label: "Saves", qos: .utility)
  ) throws {
    gameSHA256 = Data(SHA256.hash(data: game))
    // The game first. If it can't start, the files aren't touched and news of damage isn't used up.
    let core = try GameCore(game: game, clock: clock)
    var kept = try files.load(gameSHA256: gameSHA256, onlySave: startsAgain) { try Self.goOn(core, from: $0) }
    if kept.moment == nil, let save = kept.save { try core.install(save: save) }
    if !wasSaveWhole, let save = kept.save, !Self.isEmpty(save) { kept.standing = .doubtful }
    keeper = SaveKeeper(files: files, loaded: kept, queue: queue)
    loop = GameLoop(core: core)
    sound = loop.sound
    // Nothing draws yet, so this may use the drawing thread's box.
    var pixels = Data()
    if kept.moment != nil { loop.pictures.withNewest { picture, _ in pixels = Data(picture) } }
    window = WindowPicture(width: 240, height: 160, pixels: pixels)
    if kept.saveSetAside || undismissed.contains(.saveSetAside) { notices.append(.saveSetAside) }
    if kept.momentSetAside || undismissed.contains(.momentSetAside) { notices.append(.momentSetAside) }
  }

  isolated deinit {
    loop.stop()
    loop.finish()
    keeper.finish()
  }

  private nonisolated static func goOn(_ core: GameCore, from moment: Moment) throws {
    // mGBA sets the game's clock from its save only as the game restarts.
    if !moment.save.isEmpty { try core.install(save: moment.save) }
    try core.resume(moment)
    // A moment holds no picture. Play one frame for it, then go back.
    core.run(keys: [])
    core.dropSound()
    try core.resume(moment)
  }

  public func resume() {
    guard state != .playing, state != .paused(.out) else { return }
    input.holdUntilReleased()
    state = .playing
    loop.start { [keeper, weak self] core in
      keeper.look(at: core) { Task { @MainActor in self?.tellIfNotKept() } }
    }
  }

  /// The first reason stays until the game goes on, unless the cartridge comes out.
  /// The save and the moment are written without waiting for them.
  public func pause(_ reason: PauseReason) {
    guard stop(reason) else { return }
    keep(isLeaving: false) { [weak self] in Task { @MainActor in self?.tellIfNotKept() } }
  }

  /// The cartridge is in its dock again. The game stays paused.
  public func putBack() {
    if state == .paused(.out) { state = .paused(.person) }
  }

  /// False if the game was paused already.
  @discardableResult private func stop(_ reason: PauseReason) -> Bool {
    guard state == .playing else {
      if reason == .out { state = .paused(.out) }
      return false
    }
    state = .paused(reason)
    loop.stop()
    input.holdUntilReleased()
    send()
    return true
  }

  /// Takes the one the player saw, since a more serious one may have come first meanwhile.
  public func dismiss(_ notice: Notice) { notices.removeAll { $0 == notice } }

  /// Whether the game has saved anything to start again from.
  public var hasSave: Bool {
    guard let save = loop.withCore({ $0.save }) else { return false }
    return !Self.isEmpty(save)
  }

  /// An empty chip is all ones. What the game's clock adds at the end is shorter than any chip.
  private nonisolated static func isEmpty(_ save: Data) -> Bool {
    save.prefix(save.count / 512 * 512).allSatisfy { $0 == 0xFF }
  }

  /// Whether the save as it is now is surely a finished one. If not, starting again from it could lose it.
  public var isSaveWhole: Bool {
    guard let save = loop.withCore({ $0.save }) else { return true }
    return keeper.isWhole(save)
  }

  /// Pauses, lets go of every key and returns once the save and the moment are on disk. False if one isn't.
  /// Call it before opening the same game again.
  @discardableResult public func leaveForeground() -> Bool {
    stop(.leftApp)
    input.holdUntilReleased()
    keep(isLeaving: true)
    keeper.finish()
    tellIfNotKept()
    return !keeper.isFailing
  }

  private func keep(isLeaving: Bool, whenDone: @escaping @Sendable () -> Void = {}) {
    let (state, save) = loop.withCore { core in (Result { try core.saveState() }, core.save) }
    let moment = Result {
      Moment(
        gameSHA256: gameSHA256, mgbaCommit: GameCore.emulatorCommit, stateVersion: GameCore.stateVersion,
        save: save ?? Data(), state: try state.get())
    }
    keeper.keep(moment, save: save, isLeaving: isLeaving, whenDone: whenDone)
  }

  private func tellIfNotKept() {
    notices.removeAll { $0 == .notKept }
    if keeper.isFailing { notices.insert(.notKept, at: 0) }
  }

  private func send(after before: InputMixer? = nil) {
    let (input, speed) = (input, speed)
    #if DEBUG || METER
      let pressedAt = loop.meter?.press(from: before, to: input)
    #endif
    loop.change {
      ($0.input, $0.speed) = (input, speed)
      #if DEBUG || METER
        if $0.isRunning { $0.pressedAt = $0.pressedAt ?? pressedAt }
      #endif
    }
  }

  /// How many frames the game has played since it opened.
  public nonisolated var framesPlayed: Int { loop.framesPlayed }

  /// Tell it every refresh of the screen, from a thread that never draws. A late one makes the sound run dry.
  public nonisolated func screenRefreshed(at time: Double, interval: Double) {
    loop.refreshed(at: time, interval: interval)
  }

  /// The newest finished picture: 240 × 160 pixels of red, green, blue and 255. Only from the drawing thread.
  public nonisolated func withNewestPicture(_ body: (UnsafeRawBufferPointer) -> Void) {
    loop.pictures.withNewest { picture, _ in body(picture) }
  }

  /// The newest finished picture with the frame number it came from. Only from the drawing thread.
  public nonisolated func withNewestPicture(_ body: (UnsafeRawBufferPointer, UInt64) -> Void) {
    loop.pictures.withNewest(body)
  }
}
