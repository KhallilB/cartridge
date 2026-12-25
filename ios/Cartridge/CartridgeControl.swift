import CartridgeKit
import QuartzCore

/// Whether the dock and the round key show beside a real controller.
@Observable final class CartridgeControl {
  private(set) var isPeeking = false { didSet { if isPeeking { timesShown += 1 } } }
  /// For the tests.
  @ObservationIgnored private(set) var timesShown = 0
  @ObservationIgnored private var peek = DockPeek()
  @ObservationIgnored private var hiding: Task<Void, Never>?

  /// A finger came down beside a real controller. False if it only brought them up.
  func touch() -> Bool {
    defer { follow() }
    return peek.touch(at: CACurrentMediaTime())
  }

  /// A finger is on them, or no longer is.
  func hold(_ isHeld: Bool) {
    peek.hold(isHeld, at: CACurrentMediaTime())
    follow()
  }

  /// A controller has come or gone.
  func startAgain() {
    peek = DockPeek()
    follow()
  }

  private func follow() {
    let now = CACurrentMediaTime()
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
