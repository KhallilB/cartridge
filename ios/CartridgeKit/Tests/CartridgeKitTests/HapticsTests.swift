import CartridgeKit
import Foundation
import Testing

/// Plays with a finger on the screen and writes down what the phone would let it feel.
@MainActor @Suite struct HapticsTests {
  @MainActor private final class Phone {
    let haptics: Haptics
    let session: GameSession
    var isAttached = false
    private(set) var felt: [Haptics.Tap] = []
    private var endOfTurn: [@MainActor () -> Void] = []
    private let folder = Folder()

    init(isOn: Bool = true) throws {
      session = try GameSession(game: Data(homebrew), files: folder.files)
      weak var phone: Phone?
      haptics = Haptics(isOn: isOn) { phone?.endOfTurn.append($0) }
      phone = self
      haptics.onTap = { [unowned self] in felt.append($0) }
      haptics.isAttached = { [unowned self] in isAttached }
      session.onInput = { [haptics] in haptics.hold($0.fingers) }
      session.resume()
      nextTurn()
    }

    /// What is held when the time is `time`.
    func touch(_ keys: KeySet, at time: Double = 1) { session.input.touch(keys, at: time) }

    func nextTurn() {
      let work = endOfTurn
      endOfTurn = []
      for work in work { work() }
    }

    /// What was felt since the last time, once this turn is over.
    func feel() -> [Haptics.Tap] {
      nextTurn()
      defer { felt = [] }
      return felt
    }
  }

  @Test func tenKeysAtOnceGiveOneTap() throws {
    let phone = try Phone()
    var held: KeySet = []
    for (_, key) in KeySet.names {
      held.formUnion(key)
      phone.touch(held)
    }
    #expect(phone.felt.isEmpty, "nothing until every finger that moved with it has been seen")
    #expect(phone.feel() == [.press])
    #expect(phone.feel().isEmpty, "a held key says nothing more")
    for (_, key) in KeySet.names {
      held.subtract(key)
      phone.touch(held)
    }
    #expect(phone.feel() == [.release])
  }

  /// The game sees a quick tap for 80 ms. The finger is long gone by then.
  @Test func aTapIsFeltAsTheFingerLandsAndAsItLifts() throws {
    let phone = try Phone()
    phone.touch(.a, at: 1)
    #expect(phone.feel() == [.press])
    phone.touch([], at: 1.010)
    #expect(phone.session.input.keys(at: 1.010) == .a)
    #expect(phone.feel() == [.release])
    #expect(phone.feel().isEmpty)
  }

  @Test func theFirmestOfThoseAtOnceWins() throws {
    let phone = try Phone()
    phone.touch(.a)
    _ = phone.feel()
    phone.touch([])
    phone.touch(.b)
    #expect(phone.feel() == [.press])
    phone.touch(.l)
    phone.touch([])
    #expect(phone.feel() == [.press])
    phone.haptics.knock()
    phone.touch(.a)
    #expect(phone.feel() == [.knock])
  }

  @Test func aReleaseIsSofterThanAPressAndAKnockIsFirmer() {
    let strengths = [Haptics.Tap.release, .press, .knock].map(\.intensity)
    #expect(0 < strengths[0] && strengths[0] < strengths[1] && strengths[1] < strengths[2] && strengths[2] <= 1)
  }

  /// An engine can take a while to start. What waited for it would be felt late, and all at once.
  @Test func aTapThatHadToWaitIsNotPlayedLate() {
    #expect(Haptics.isStillFelt(asked: 0, now: 0.05))
    for wait in [0, 0.008, 0.049] { #expect(Haptics.isStillFelt(asked: 100, now: 100 + wait), "\(wait)") }
    for wait in [0.051, 0.2, 5] { #expect(!Haptics.isStillFelt(asked: 100, now: 100 + wait), "\(wait)") }
  }

  @Test func slidingAcrossTheDpadTapsForEachNewDirection() throws {
    let phone = try Phone()
    let slide: [(KeySet, [Haptics.Tap])] = [
      (.right, [.press]), ([.right, .up], [.press]), (.up, [.release]), (.left, [.press]), (.left, []),
    ]
    for (keys, taps) in slide {
      phone.touch(keys)
      #expect(phone.feel() == taps, "\(keys)")
    }
  }

  @Test func theRoundKeyIsFeltLikeTheOthers() throws {
    let phone = try Phone()
    phone.haptics.hold(roundKey: true)
    phone.haptics.hold(roundKey: true)
    phone.session.pause(.person)
    #expect(phone.feel() == [.press])
    phone.haptics.hold(roundKey: false)
    #expect(phone.feel() == [.release])
  }

  // MARK: Keys that nobody let go

  enum Stop: CaseIterable { case pause, call, question, cartridge }

  @Test(arguments: Stop.allCases) func keysLetGoByAStopAreNotFelt(stop: Stop) throws {
    let phone = try Phone()
    phone.touch([.a, .right])
    #expect(phone.feel() == [.press])
    switch stop {
    case .pause: phone.session.pause(.person)
    case .call: phone.session.leaveForeground()
    case .question: phone.session.input.holdUntilReleased()
    case .cartridge: phone.session.pause(.out)
    }
    #expect(phone.session.input.keys(at: 2).isEmpty)
    #expect(phone.feel().isEmpty)
    phone.touch(.a)
    phone.touch([])
    #expect(phone.feel().isEmpty, "nor when the fingers lift from what presses nothing")
    phone.touch(.b)
    #expect(phone.feel() == [.press], "a new press is")
  }

  /// A turn takes every finger away, and a call can take one of two.
  @Test(arguments: [KeySet(), .b]) func keysTakenFromAFingerAreNotFelt(left: KeySet) throws {
    let phone = try Phone()
    phone.touch([.a, .b])
    phone.haptics.hold(roundKey: true)
    #expect(phone.feel() == [.press])
    phone.haptics.take(leaving: left)
    phone.touch(left)
    phone.haptics.hold(roundKey: false)
    #expect(phone.feel().isEmpty)
    phone.touch([])
    #expect(phone.feel() == (left.isEmpty ? [] : [.release]))
  }

  // MARK: When there is nothing to feel

  @Test func nothingIsFeltBesideAController() throws {
    let phone = try Phone()
    phone.isAttached = true
    phone.touch(.a)
    phone.haptics.hold(roundKey: true)
    phone.haptics.knock()
    phone.haptics.isOn = false
    phone.haptics.isOn = true
    #expect(phone.feel().isEmpty)
    phone.isAttached = false
    #expect(phone.feel().isEmpty, "nor later")
    phone.touch([.a, .b])
    #expect(phone.feel() == [.press])
  }

  @Test func aControllerOrAKeyboardIsNeverFelt() throws {
    let phone = try Phone()
    phone.session.input.keyboard(.a)
    phone.session.input.pad(PadState(pressed: [.south]), map: .nintendo)
    #expect(phone.feel().isEmpty)
  }

  @Test func turnedOffNothingIsFeltAndTurningItOnGivesOneTap() throws {
    let phone = try Phone(isOn: false)
    phone.touch(.a)
    phone.haptics.knock()
    #expect(phone.feel().isEmpty)
    phone.haptics.isOn = true
    #expect(phone.feel() == [.press])
    phone.haptics.isOn = true
    #expect(phone.feel().isEmpty, "it was on already")
    phone.touch([.a, .b])
    phone.haptics.isOn = false
    #expect(phone.feel().isEmpty)
  }
}
