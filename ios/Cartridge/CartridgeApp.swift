import CartridgeKit
import SwiftUI

@main struct CartridgeApp: App {
  @State private var player = Player()
  @Environment(\.scenePhase) private var phase

  var body: some Scene {
    WindowGroup {
      GameScreen(player: player).task { await player.open() }
    }
    .onChange(of: phase, initial: true) { old, new in
      if new == .active {
        player.cameToFront()
      } else if old == .active {
        // The app is also inactive for a moment as it starts, with nothing to leave.
        player.left()
      }
    }
  }
}

/// The game on this phone, and what must start and stop with it.
@Observable final class Player {
  enum State {
    case opening, noGames
    case failed(String)
    case open(GameSession, GamePicture)
  }

  private(set) var state = State.opening
  let controllers = ControllerWatcher(source: SystemPads())
  let cartridge = CartridgeControl()
  /// The keys held may have changed.
  @ObservationIgnored var onKeys: () -> Void = {}
  @ObservationIgnored var isRoundKeyHeld = false { didSet { onKeys() } }
  @ObservationIgnored private var sound: SoundOutput?
  @ObservationIgnored private var isInFront = false
  @ObservationIgnored private var isOpening = false
  /// The controller in use went while the app was away.
  @ObservationIgnored private var leftWhileAway = false

  private var session: GameSession? {
    if case .open(let session, _) = state { session } else { nil }
  }

  func open() async {
    // Two sessions on one game's files would cost the player a save.
    guard session == nil, !isOpening else { return }
    guard let place = Bundle.main.url(forResource: "play-test", withExtension: nil) else { return state = .noGames }
    (state, isOpening) = (.opening, true)
    defer { isOpening = false }
    do {
      let picture = try await GamePicture.make()
      guard let game = try? Data(contentsOf: place) else { throw GameCoreError.notAGame }
      let session = try GameSession(game: game, files: SaveFiles(folder: Self.folder))
      picture.start(session)
      sound = SoundOutput(ring: session.sound)
      state = .open(session, picture)
      watchControllers()
      if isInFront { playOn() }
    } catch {
      state = .failed(Self.words(for: error))
    }
  }

  private static var folder: URL {
    #if DEBUG
      // Each test brings a folder of its own.
      if let folder = ProcessInfo.processInfo.environment["CARTRIDGE_SAVES"] { return URL(filePath: folder) }
    #endif
    return .applicationSupportDirectory.appending(path: "Games/play-test")
  }

  private static func words(for error: any Error) -> String {
    let isFull =
      (error as? SaveFiles.Failure) == .system(ENOSPC) || (error as? CocoaError)?.code == .fileWriteOutOfSpace
    if isFull { return "This iPhone is full, so your save can't be kept safe. Free some space, then try again." }
    // Only reading and rescuing the save throw these.
    let isSave = error is SaveFiles.Failure || error is CocoaError || error is POSIXError
    return isSave ? "Your save can't be read right now. The game won't start without it." : "The game couldn't start."
  }

  private func watchControllers() {
    controllers.onState = { [weak self] pad in
      let isXbox = self?.controllers.active?.kind.contains("Xbox") ?? false
      self?.press { $0.pad(pad, map: isXbox ? .xbox : .nintendo) }
    }
    controllers.onTyped = { [weak self] keys in self?.press { $0.keyboard(keys) } }
    controllers.onLeft = { [weak self] in self?.controllerLeft() }
    controllers.start()
  }

  private func controllerLeft() {
    if isInFront { pause(.controllerLeft) } else { leftWhileAway = true }
  }

  /// Any key plays on, but one held since before the pause must be let go first.
  func press(_ change: (inout InputMixer) -> Void) {
    guard let session else { return }
    change(&session.input)
    if !isPlaying, session.input.isPressed(at: CACurrentMediaTime()) { playOn() }
    onKeys()
  }

  /// Fingers, a controller and a keyboard together.
  var input: InputMixer { session?.input ?? InputMixer() }

  var heldKeys: KeySet {
    var input = input
    return input.keys(at: CACurrentMediaTime())
  }

  var isPlaying: Bool { session?.state == .playing }

  func pause(_ reason: PauseReason) { session?.pause(reason) }

  func playOn() {
    guard isInFront else { return }
    session?.resume()
  }

  func cameToFront() {
    isInFront = true
    if session?.state == .paused(.leftApp) {
      playOn()
      if leftWhileAway, controllers.active == nil { pause(.controllerLeft) }
    }
    leftWhileAway = false
    follow()
  }

  func left() {
    isInFront = false
    session?.leaveForeground()
    follow()
  }

  /// Sound, drawing and the screen's own sleep go with the game, whatever stopped or started it.
  func follow() {
    guard case .open(let session, let picture) = state else { return }
    let isPlaying = session.state == .playing
    picture.follow(isPlaying: isPlaying, isInFront: isInFront)
    sound?.play(isPlaying)
    UIApplication.shared.isIdleTimerDisabled = isPlaying
    // A pause lets go of every key.
    onKeys()
  }

  #if DEBUG
    @ObservationIgnored weak var controllerPicture: ControllerPicture?

    /// What the tests read.
    var report: String {
      guard case .open(let session, let picture) = state else { return "" }
      let drawn = controllerPicture?.drawn.load(ordering: .relaxed) ?? 0
      return "\(picture.dot) frames=\(session.framesPlayed) dry=\(sound?.timesDry ?? 0) helpings=\(sound?.helpings ?? 0)"
        + " drawn=\(drawn) peeks=\(cartridge.timesShown)"
    }
  #endif
}
