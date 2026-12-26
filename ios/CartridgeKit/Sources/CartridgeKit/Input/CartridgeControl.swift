import CoreGraphics
import Observation

/// The cartridge under a finger, and whether its dock and the round key show beside a real controller.
@MainActor @Observable public final class CartridgeControl {
  /// It has left its dock and hasn't come home yet.
  public private(set) var isOut = false
  /// High enough that letting go would leave it out.
  public private(set) var isUp = false
  @ObservationIgnored public var onOut: () -> Void = {}
  /// Asks whether to start again: once each time it is home after it was out, and when VoiceOver chooses it at home.
  @ObservationIgnored public var onAsk: () -> Void = {}
  /// It has come home from far enough to be felt, just as its dock dips.
  @ObservationIgnored public var onKnock: () -> Void = {}
  /// Moves the one that is drawn.
  @ObservationIgnored public var onMove: (CartridgeMove) -> Void = { _ in }
  /// How high it is drawn now, in lifts.
  @ObservationIgnored public var liftShown: () -> Double = { 0 }
  /// The question is open.
  @ObservationIgnored public var isAsking: () -> Bool = { false }
  /// Decides where it goes.
  @ObservationIgnored public private(set) var seat = CartridgeSeat()
  @ObservationIgnored private var pull: CartridgePull?

  public private(set) var isPeeking = false { didSet { if isPeeking { timesShown += 1 } } }
  /// For the tests.
  @ObservationIgnored public private(set) var timesShown = 0
  @ObservationIgnored private var peek = DockPeek()
  @ObservationIgnored private var isRoundKeyHeld = false
  @ObservationIgnored private var hiding: Task<Void, Never>?
  private let now: () -> Double
  private let sleep: @MainActor (Double) async -> Void

  /// `now` is the time in seconds, and `sleep` waits until such a time. A test hands in its own.
  public init(now: @escaping () -> Double, sleep: @escaping @MainActor (Double) async -> Void) {
    (self.now, self.sleep) = (now, sleep)
  }

  isolated deinit { hiding?.cancel() }

  // MARK: The cartridge

  /// `points` is how far it rises in one lift.
  public func grab(at y: CGFloat, points: CGFloat) {
    guard !isAsking() else { return }
    pull = CartridgePull(at: y, lift: liftShown(), points: points)
    follow()
  }

  public func pull(to y: CGFloat) {
    if let lift = pull?.move(to: y) { move(.drag(lift: lift)) }
  }

  public func letGo() {
    guard let pull else { return }
    self.pull = nil
    move(pull.isMoved ? .drop : .tap)
  }

  /// A call, or a turn of the phone, ends a pull without a choice.
  public func cancelPull() {
    guard pull != nil else { return }
    pull = nil
    move(.cancel)
  }

  public func pressIn() {
    guard isOut else { return }
    pull = nil
    move(.pressIn)
  }

  /// Without a drag.
  public func pullOut() {
    guard !isOut, !isAsking() else { return }
    pull = nil
    move(.pullOut)
  }

  /// What VoiceOver does with it.
  public func activate() {
    guard !isOut else { return pressIn() }
    cancelPull()
    onAsk()
  }

  /// A controller's buttons.
  public func obey(_ actions: Set<AppAction>) {
    if actions.contains(.loadVersion) { pressIn() }
  }

  /// The app is left, and nobody presses it in: it is just home when the app comes back, without a knock.
  public func putHome() {
    cancelPull()
    isOut = false
    move(.pressIn)
    _ = seat.knocks()
  }

  /// The drawn one has arrived.
  public func landed() {
    if seat.knocks() { onKnock() }
    guard isOut, seat.isHome else { return }
    // A finger that took hold of it on its way must not pull it out under the question.
    (isOut, pull) = (false, nil)
    follow()
    onAsk()
  }

  private func move(_ move: CartridgeMove) {
    seat.take(move)
    seat.settle()
    if isUp != seat.isUp { isUp.toggle() }
    if seat.isOut, !isOut {
      isOut = true
      onOut()
    }
    onMove(move)
    follow()
  }

  // MARK: Beside a real controller

  /// A finger came down beside a real controller. False if it only brought them up.
  public func touch() -> Bool {
    defer { follow() }
    return peek.touch(at: now())
  }

  public func holdRoundKey(_ isHeld: Bool) {
    isRoundKeyHeld = isHeld
    follow()
  }

  /// A controller has come or gone.
  public func controllerChanged() {
    cancelPull()
    peek = DockPeek()
    follow()
  }

  private func follow() {
    let now = now()
    peek.hold(isRoundKeyHeld || pull != nil || isOut, at: now)
    let isShown = peek.isShown(at: now)
    if isShown != isPeeking { isPeeking = isShown }
    hiding?.cancel()
    guard isShown, let end = peek.hidesAt else { return }
    hiding = Task { [weak self, sleep] in
      await sleep(end)
      if !Task.isCancelled { self?.follow() }
    }
  }
}
