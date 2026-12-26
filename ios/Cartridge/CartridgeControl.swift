import CartridgeKit
import QuartzCore

/// The cartridge under a finger, and whether its dock and the round key show beside a real controller.
@Observable final class CartridgeControl {
  /// It has left its dock and hasn't come home yet.
  private(set) var isOut = false
  /// High enough that letting go would leave it out.
  private(set) var isUp = false
  @ObservationIgnored var onOut: () -> Void = {}
  /// It is home after it was out. Called once each time.
  @ObservationIgnored var onSeat: () -> Void = {}
  /// Moves the one that is drawn.
  @ObservationIgnored var onMove: (CartridgeMove) -> Void = { _ in }
  /// How high it is drawn now, in lifts.
  @ObservationIgnored var liftShown: () -> Double = { 0 }
  /// Decides where it goes.
  @ObservationIgnored private(set) var seat = CartridgeSeat()
  @ObservationIgnored private var pull: CartridgePull?

  private(set) var isPeeking = false { didSet { if isPeeking { timesShown += 1 } } }
  /// For the tests.
  @ObservationIgnored private(set) var timesShown = 0
  @ObservationIgnored private var peek = DockPeek()
  @ObservationIgnored private var isRoundKeyHeld = false
  @ObservationIgnored private var hiding: Task<Void, Never>?

  // MARK: The cartridge

  /// `points` is how far it rises in one lift.
  func grab(at y: CGFloat, points: CGFloat) {
    pull = CartridgePull(at: y, lift: liftShown(), points: points)
    follow()
  }

  func pull(to y: CGFloat) {
    if let lift = pull?.move(to: y) { move(.drag(lift: lift)) }
  }

  func letGo() {
    guard let pull else { return }
    self.pull = nil
    move(pull.isMoved ? .drop : .tap)
  }

  /// A call, or a turn of the phone, ends a pull without a choice.
  func cancelPull() {
    guard pull != nil else { return }
    pull = nil
    move(.cancel)
  }

  func pressIn() {
    guard isOut else { return }
    pull = nil
    move(.pressIn)
  }

  /// The app is left, and nobody presses it in: it is just home when the app comes back.
  func putHome() {
    cancelPull()
    isOut = false
    move(.pressIn)
  }

  /// The drawn one has arrived.
  func landed() {
    guard isOut, seat.isHome else { return }
    // A finger that took hold of it on its way must not pull it out under the question.
    (isOut, pull) = (false, nil)
    follow()
    onSeat()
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
  func touch() -> Bool {
    defer { follow() }
    return peek.touch(at: CACurrentMediaTime())
  }

  func holdRoundKey(_ isHeld: Bool) {
    isRoundKeyHeld = isHeld
    follow()
  }

  /// A controller has come or gone.
  func controllerChanged() {
    cancelPull()
    peek = DockPeek()
    follow()
  }

  private func follow() {
    let now = CACurrentMediaTime()
    peek.hold(isRoundKeyHeld || pull != nil || isOut, at: now)
    let isShown = peek.isShown(at: now)
    if isShown != isPeeking { isPeeking = isShown }
    hiding?.cancel()
    guard isShown, let end = peek.hidesAt else { return }
    hiding = Task { [weak self] in
      try? await Task.sleep(for: .seconds(end - now))
      if !Task.isCancelled { self?.follow() }
    }
  }
}
