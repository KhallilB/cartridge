import CartridgeKit
import SwiftUI

@main struct CartridgeApp: App {
  @State private var player = Player()
  @Environment(\.scenePhase) private var phase

  var body: some Scene {
    WindowGroup {
      GameScreen(player: player).task {
        #if DEBUG
          // As if "Try again" was tapped twice at once.
          if CommandLine.arguments.contains("-open-twice") { Task { await player.open() } }
        #endif
        await player.open()
      }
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
  let cartridge: CartridgeControl
  /// How this player wants the keys, haptics and a controller's buttons.
  let controls = ControlsKeeper(folder: testFolder ?? .applicationSupportDirectory)
  let library = GameLibrary(folder: (testFolder ?? .applicationSupportDirectory).appending(path: "Games"))
  var isPickingGame = false
  var importError: String?
  let haptics: Haptics
  let menu: ControlsMenu
  /// The cartridge is back in, and the player is asked whether to start again.
  private(set) var isAsking = false
  /// What that would start from. Otherwise it is the game's beginning.
  private(set) var hasSave = false
  /// False while the game may be in the middle of saving.
  private(set) var isSaveWhole = true
  /// The keys held may have changed.
  @ObservationIgnored var onKeys: () -> Void = {}
  @ObservationIgnored var isRoundKeyHeld = false {
    didSet {
      onKeys()
      haptics.hold(roundKey: isRoundKeyHeld)
    }
  }
  @ObservationIgnored private let taps = HapticPlayer()
  @ObservationIgnored private var sound: SoundOutput?
  private var isInFront = false
  /// What VoiceOver has been told.
  @ObservationIgnored private var said = Sayings()
  @ObservationIgnored private var isOpening = false
  @ObservationIgnored private var isWatching = false
  /// Kept while games come and go, so its threads and textures are made once.
  @ObservationIgnored private var picture: GamePicture?
  /// The next game to open starts from its save. This stays when opening fails, for "Try again".
  @ObservationIgnored private var startsAgain = false
  /// News from the game before it, which stays until it is dismissed.
  @ObservationIgnored private var undismissed: [GameSession.Notice] = []
  /// False when the game before it may have been left in the middle of saving.
  @ObservationIgnored private var wasSaveWhole = true
  /// The controller in use went while the app was away.
  @ObservationIgnored private var leftWhileAway = false

  /// The picture in the cartridge's window. A game that started again has none of its own.
  private(set) var window: WindowPicture?

  private var session: GameSession? {
    if case .open(let session, _) = state { session } else { nil }
  }

  init() {
    // Its words follow the text size only as it opens.
    UILabel.appearance(whenContainedInInstancesOf: [UIAlertController.self]).adjustsFontForContentSizeCategory = true
    // Fingers that iOS reports together are seen in one turn of the main queue.
    haptics = Haptics(isOn: controls.settings.haptics) { work in DispatchQueue.main.async { work() } }
    let sleep: @MainActor (Double) async -> Void = { try? await Task.sleep(for: .seconds($0 - CACurrentMediaTime())) }
    cartridge = CartridgeControl(now: CACurrentMediaTime, sleep: sleep)
    var menuSleep = sleep
    #if DEBUG
      // Nothing in Controls ends by itself, so a busy Mac has the time to look at it.
      if CommandLine.arguments.contains("-long-wait") { menuSleep = { await sleep($0 + 3600) } }
    #endif
    menu = ControlsMenu(controls: controls, controllers: controllers, now: CACurrentMediaTime, sleep: menuSleep)
    menu.letGo = { [weak self] in
      self?.session?.input.holdUntilReleased()
      self?.onKeys()
    }
    cartridge.onOut = { [weak self] in self?.pause(.out) }
    cartridge.onAsk = { [weak self] in self?.ask() }
    cartridge.isAsking = { [weak self] in self?.isAsking ?? false }
    cartridge.onKnock = { [haptics] in haptics.knock() }
    haptics.isAttached = { [controllers] in controllers.active != nil }
    haptics.onTap = { [weak self] in self?.feel($0) }
    let helpers = [
      UIAccessibility.voiceOverStatusDidChangeNotification, UIAccessibility.switchControlStatusDidChangeNotification,
    ]
    for change in helpers {
      NotificationCenter.default.addObserver(forName: change, object: nil, queue: .main) { [weak self] _ in
        MainActor.assumeIsolated { self?.letGoWithoutAHelper() }
      }
    }
  }

  /// Once VoiceOver and Switch Control are both off, nobody can reach "Let go".
  private func letGoWithoutAHelper() {
    guard !UIAccessibility.isVoiceOverRunning, !UIAccessibility.isSwitchControlRunning else { return }
    session?.input.keep(KeySet(rawValue: .max), false)
    onKeys()
  }

  func open() async {
    // Two sessions on one game's files would cost the player a save. So nothing may wait between these two lines.
    guard session == nil, !isOpening else { return }
    isOpening = true
    defer { isOpening = false }
    #if DEBUG || METER
      if let answer = await momentAnswer() { return state = .failed(answer) }
    #endif
    guard currentGame() != nil else { return state = .noGames }
    state = .opening
    do {
      let picture = if let picture { picture } else { try await GamePicture.make() }
      self.picture = picture
      try openSession(on: picture)
    } catch {
      state = .failed(Self.words(for: error))
    }
  }

  func switchToGamePicker() {
    menu.close()
    isPickingGame = true
  }

  /// Imports a chosen game off the main thread, then switches only after the running game saves.
  func pick(url: URL) async {
    guard !isOpening else { return }
    isOpening = true
    defer { isOpening = false }
    let accessed = url.startAccessingSecurityScopedResource()
    defer { if accessed { url.stopAccessingSecurityScopedResource() } }
    let library = library
    let entry: GameLibrary.Entry
    do {
      entry = try await Task.detached(priority: .userInitiated) {
        try library.importGame(from: url, select: false)
      }.value
    } catch {
      importError = Self.importWords(for: error)
      return
    }
    do {
      guard try library.switchTo(entry, savingCurrent: { session?.leaveForeground() ?? true }) else {
        importError = "Your current game couldn't be saved, so it stayed open."
        return
      }
    } catch {
      importError = Self.importWords(for: error)
      return
    }
    (isAsking, startsAgain, undismissed, wasSaveWhole) = (false, false, [], true)
    sound?.play(false)
    if picture == nil { state = .opening }
    do {
      let picture = if let picture { picture } else { try await GamePicture.make() }
      self.picture = picture
      try openSession(on: picture)
    } catch {
      picture?.show(nil)
      sound = nil
      state = .failed(Self.words(for: error))
      follow()
    }
  }

  /// Starts the game from its newest save. Nothing changes if the game as it is now can't be kept first.
  func startAgain() {
    menu.close()
    isAsking = false
    guard case .open(let session, let picture) = state, session.leaveForeground() else { return }
    (startsAgain, undismissed, wasSaveWhole) = (true, session.notices, session.isSaveWhole)
    sound?.play(false)
    do {
      try openSession(on: picture)
      // What is held now presses nothing in the new game until it is let go.
      self.session?.input = session.input
    } catch {
      picture.show(nil)
      sound = nil
      state = .failed(Self.words(for: error))
      follow()
    }
  }

  private static let game = Bundle.main.url(forResource: "play-test", withExtension: nil)

  private func currentGame() -> (url: URL, folder: URL)? {
    if let entry = library.current() { return (entry.gameURL, entry.saveFolder) }
    return Self.game.map { ($0, Self.folder) }
  }

  private func openSession(on picture: GamePicture) throws {
    guard let current = currentGame(), let game = try? Data(contentsOf: current.url) else {
      throw GameCoreError.notAGame
    }
    let session = try GameSession(
      game: game, files: SaveFiles(folder: current.folder), startsAgain: startsAgain, undismissed: undismissed,
      wasSaveWhole: wasSaveWhole)
    session.onInput = { [haptics] in haptics.hold($0.fingers) }
    #if DEBUG
      opened += 1
    #endif
    startsAgain = false
    window = session.window ?? window
    picture.show(session)
    sound = SoundOutput(ring: session.sound)
    state = .open(session, picture)
    if !isWatching { watchControllers() }
    if isInFront { playOn() }
    follow()
  }

  private static var folder: URL { testFolder ?? .applicationSupportDirectory.appending(path: "Games/play-test") }

  /// Each test brings a folder of its own.
  private static var testFolder: URL? {
    #if DEBUG
      ProcessInfo.processInfo.environment["CARTRIDGE_SAVES"].map { URL(filePath: $0) }
    #else
      nil
    #endif
  }

  private static func words(for error: any Error) -> String {
    let isFull =
      (error as? SaveFiles.Failure) == .system(ENOSPC) || (error as? CocoaError)?.code == .fileWriteOutOfSpace
    if isFull { return "This iPhone is full, so your save can't be kept safe. Free some space, then try again." }
    // Only reading and rescuing the save throw these.
    let isSave = error is SaveFiles.Failure || error is CocoaError || error is POSIXError
    return isSave ? "Your save can't be read right now. The game won't start without it." : "The game couldn't start."
  }

  private static func importWords(for error: any Error) -> String {
    let isFull =
      (error as? SaveFiles.Failure) == .system(ENOSPC) || (error as? CocoaError)?.code == .fileWriteOutOfSpace
    if isFull { return "This iPhone is full. Free some space, then try again." }
    switch error as? GameLibraryError {
    case .empty: return "That file is empty."
    case .tooLarge: return "That game is larger than 32 MB."
    case .notAGame: return "That file isn't a game Cartridge can play."
    case .missing: return "That game couldn't be found."
    case .unreadable: return "That game couldn't be read."
    case .noMemory: return "This iPhone didn't have enough memory to open that game."
    case nil: return "That game couldn't be opened."
    }
  }

  /// Asks whether to start again. The game waits for the answer.
  func ask() {
    guard let session else { return }
    menu.close()
    session.pause(.person)
    session.putBack()
    session.input.holdUntilReleased()
    (isAsking, hasSave, isSaveWhole) = (true, session.hasSave, session.isSaveWhole)
  }

  /// The question is closed, and the game goes on where it was.
  func keepPlaying() {
    guard isAsking else { return }
    isAsking = false
    playOn()
  }

  private func feel(_ tap: Haptics.Tap) {
    taps.play(tap)
    #if DEBUG
      felt[tap, default: 0] += 1
    #endif
  }

  private func watchControllers() {
    controllers.onState = { [weak self] pad in
      guard let self else { return }
      let map = menu.map
      // The press that pauses the game doesn't open the screen as well.
      let canOpen = canOpenControls
      press { $0.pad(pad, map: map) }
      menu.read(pad, canOpen: canOpen)
      cartridge.obey(input.actions)
    }
    controllers.onTyped = { [weak self] keys in self?.press { $0.keyboard(keys) } }
    controllers.onLeft = { [weak self] in self?.controllerLeft() }
    controllers.start()
    isWatching = true
  }

  private func controllerLeft() {
    if isInFront { pause(.controllerLeft) } else { leftWhileAway = true }
  }

  /// Any key plays on, but one held since before the pause must be let go first.
  func press(_ change: (inout InputMixer) -> Void) {
    guard let session else { return }
    change(&session.input)
    if isAsking {
      // A controller can't reach the question's buttons, so A and B choose the first.
      if !heldKeys.isDisjoint(with: [.a, .b]) { keepPlaying() }
    } else if !isPlaying, session.input.isPressed(at: CACurrentMediaTime()) { playOn() }
    onKeys()
  }

  /// VoiceOver's double tap. Like a finger's, it plays on after a pause.
  func tap(_ key: KeySet) { press { $0.tap(key, at: CACurrentMediaTime()) } }

  /// VoiceOver's "Hold" and "Let go". Only a game being played has keys to hold.
  func keep(_ key: KeySet, _ isHeld: Bool) {
    if isPlaying { press { $0.keep(key, isHeld) } } else { playOn() }
  }

  /// Fingers, VoiceOver, a controller and a keyboard together.
  var input: InputMixer { session?.input ?? InputMixer() }

  var heldKeys: KeySet {
    var input = input
    return input.keys(at: CACurrentMediaTime())
  }

  var isPlaying: Bool { session?.state == .playing }

  func pause(_ reason: PauseReason) { session?.pause(reason) }

  /// Only from a paused game whose cartridge is in.
  var canOpenControls: Bool {
    guard case .paused(let reason) = session?.state else { return false }
    return reason != .out && !isAsking
  }

  func playOn() {
    guard isInFront, !isAsking, !menu.isOpen else { return }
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
    cartridge.putHome()
    menu.rest()
    session?.leaveForeground()
    session?.putBack()
    controls.finish()
    follow()
  }

  /// What VoiceOver could say now. While the app is away it says nothing.
  var sayings: Sayings? {
    guard isInFront, let session else { return nil }
    var now = Sayings()
    if case .paused(let reason) = session.state { now.pause = reason }
    now.isAttached = controllers.active != nil
    now.messages = session.notices.prefix(1).map(\.words)
    now.hidden = session.notices.dropFirst().map(\.words)
    if menu.isOpen { now.messages += controls.messages + menu.sayings } else { now.hidden += controls.messages }
    return now
  }

  /// Says once what is new.
  func tell() {
    guard var now = sayings else { return }
    let news = now.news(since: said)
    said = now
    guard let news else { return }
    var words = AttributedString(news)
    // Or VoiceOver would drop it for the name of what it turns to.
    words.accessibilitySpeechAnnouncementPriority = .high
    AccessibilityNotification.Announcement(words).post()
    #if DEBUG
      spoken += news + "\n"
      if let folder = Self.testFolder { try? Data(spoken.utf8).write(to: folder.appending(path: "spoken")) }
    #endif
  }

  /// Sound, drawing and the screen's own sleep go with the game, whatever stopped or started it.
  func follow() {
    let isPlaying = isPlaying
    // Without a game there is nothing to draw, so the links stay off.
    picture?.follow(isPlaying: isPlaying, isInFront: isInFront && session != nil)
    sound?.play(isPlaying)
    #if DEBUG || METER
      if !isPlaying { Meter.shared?.save(in: Self.testFolder ?? .documentsDirectory) }
    #endif
    UIApplication.shared.isIdleTimerDisabled = isPlaying
    // A pause lets go of every key.
    onKeys()
  }

  #if DEBUG
    @ObservationIgnored var controllerReport: () -> String = { "" }
    /// How often the screens over the game were told to animate.
    @ObservationIgnored var fades = 0
    /// How many sessions were ever made.
    @ObservationIgnored private var opened = 0

    @ObservationIgnored private var spoken = ""
    @ObservationIgnored private var felt: [Haptics.Tap: Int] = [:]

    /// How many threads still follow the screen, for the tests.
    var links: Int { picture?.links ?? 0 }

    /// How often one has asked whether to.
    var asks: Int { picture?.asks ?? 0 }

    /// What the tests read.
    var report: String {
      guard case .open(let session, let picture) = state else { return "" }
      return "\(picture.dot) a=\(picture.picturesWithA) frames=\(session.framesPlayed) dry=\(sound?.timesDry ?? 0) helpings=\(sound?.helpings ?? 0)"
        + " blocks=\(picture.blocks) \(controllerReport()) fades=\(fades) peeks=\(cartridge.timesShown)"
        + " presses=\(felt[.press] ?? 0) releases=\(felt[.release] ?? 0) knocks=\(felt[.knock] ?? 0)"
        + " speakers=\(SoundOutput.alive.load(ordering: .relaxed))"
        + " opened=\(opened) threads=\(threadCount(named: ["Game", "Clock", "Picture", "Controller"]))"
    }
  #endif
}
