/// Decides what the phone lets a hand feel: one tap at most for what happens at once, after the game has its keys.
@MainActor public final class Haptics {
  /// From the softest to the firmest. The firmest of those due wins.
  public enum Tap: Int, CaseIterable, Sendable {
    case release, press, knock

    /// How strong it is and how sharp, from 0 to 1.
    public var intensity: Float { [0.35, 0.65, 1][rawValue] }
    public var sharpness: Float { [0.3, 0.6, 0.35][rawValue] }
  }

  /// Plays one. It must return at once.
  public var onTap: (Tap) -> Void = { _ in }
  /// Nothing is felt beside a real controller.
  public var isAttached: () -> Bool = { false }
  /// Turning it on gives one tap, to feel what was chosen.
  public var isOn: Bool { didSet { if isOn, !oldValue { add(.press) } } }

  private var held: KeySet = []
  private var isRoundKeyHeld = false
  private var due: Tap?
  private let afterThisTurn: (@escaping @MainActor () -> Void) -> Void

  /// `afterThisTurn` runs its work once the fingers that moved together have all been seen.
  public init(isOn: Bool = true, afterThisTurn: @escaping (@escaping @MainActor () -> Void) -> Void) {
    (self.isOn, self.afterThisTurn) = (isOn, afterThisTurn)
  }

  /// The keys fingers hold now. Nil when the game has let go of them all, which isn't felt.
  public func hold(_ keys: KeySet?) {
    guard let keys else { return held = [] }
    if !keys.isSubset(of: held) { add(.press) } else if keys != held { add(.release) }
    held = keys
  }

  public func hold(roundKey: Bool) {
    if roundKey != isRoundKeyHeld { add(roundKey ? .press : .release) }
    isRoundKeyHeld = roundKey
  }

  /// A turn of the phone or a call took the other keys from the fingers, and nobody let them go.
  public func take(leaving keys: KeySet = [], roundKey: Bool = false) {
    (held, isRoundKeyHeld) = (held.intersection(keys), isRoundKeyHeld && roundKey)
  }

  /// A tap that waited longer, for the engine to start, would feel like another press.
  /// 50 ms is a guess until that start is measured on a phone.
  public nonisolated static func isStillFelt(asked: Double, now: Double) -> Bool { now - asked <= 0.05 }

  /// The cartridge seats.
  public func knock() { add(.knock) }

  private func add(_ tap: Tap) {
    if let due { return self.due = due.rawValue > tap.rawValue ? due : tap }
    due = tap
    afterThisTurn { [weak self] in self?.play() }
  }

  private func play() {
    guard let tap = due else { return }
    due = nil
    if isOn, !isAttached() { onTap(tap) }
  }
}
