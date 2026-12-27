@testable import CartridgeKit
import Foundation
import Testing

/// The cartridge in a finger, with the drawn one played as the screen plays it.
@MainActor @Suite struct CartridgeControlTests {
  /// Time that passes only when told to.
  @MainActor fileprivate final class Time {
    var now = 100.0

    /// When each wait that still goes on would end.
    private(set) var ends: [Double] = []

    func sleep(until end: Double) async {
      ends.append(end)
      defer { ends.remove(at: ends.firstIndex(of: end)!) }
      while now < end, !Task.isCancelled { try? await Task.sleep(for: .milliseconds(1)) }
    }
  }

  @MainActor fileprivate final class Hand {
    let time = Time()
    let control: CartridgeControl
    var drawn: ControllerFrames
    private(set) var outs = 0, questions = 0, knocks = 0
    /// The pictures in which its dock began to dip, also as it swings back, and those of each knock.
    private(set) var dips: [Int] = [], knockedAt: [Int] = []
    private var count = 0, wasDipped = false
    var isAsking = false

    init(isAttached: Bool = false) {
      let screen = Screen.tall
      control = CartridgeControl(now: { [time] in time.now }, sleep: time.sleep(until:))
      drawn = ControllerFrames(
        .init(
          layout: screen.layout(), size: screen.size, ratio: 1, scheme: Scheme.all[0], isAttached: isAttached,
          isCalm: false))
      control.onOut = { [unowned self] in outs += 1 }
      control.onAsk = { [unowned self] in questions += 1 }
      control.onKnock = { [unowned self] in
        knocks += 1
        knockedAt.append(count)
      }
      control.onMove = { [unowned self] in drawn.move($0) }
      control.isAsking = { [unowned self] in isAsking }
      control.liftShown = { [unowned self] in drawn.cartridge.lift }
    }

    /// Two seconds of pictures, which is longer than any way home. The app is told of every one that shows it home.
    func play(_ pictures: Int = 120) {
      for _ in 0..<pictures {
        time.now += 1.0 / 60
        count += 1
        let isDipped = drawn.next(at: time.now).map { ($0.picture.dock?.dip ?? 0) > 0 } ?? false
        if isDipped, !wasDipped { dips.append(count) }
        wasDipped = isDipped
        if drawn.cartridge.isHome { control.landed() }
      }
    }

    /// Up by so many points, or down when it is less than 0. One lift is 10 points.
    func pull(_ points: CGFloat) {
      control.grab(at: 0, points: 10)
      control.pull(to: -points)
    }

    func pullOut() {
      pull(40)
      control.letGo()
      play()
    }
  }

  @Test func aShortPullChangesNothing() {
    let hand = Hand()
    hand.pull(8)
    hand.control.letGo()
    hand.play()
    #expect(!hand.control.isOut && hand.outs == 0 && hand.questions == 0)
  }

  @Test func itAsksOnceEachTimeItComesHome() {
    let hand = Hand()
    for round in 1...2 {
      hand.pullOut()
      hand.control.landed()
      #expect(hand.control.isOut && hand.outs == round && hand.questions == round - 1)
      hand.control.grab(at: 0, points: 10)
      hand.control.letGo()
      #expect(hand.questions == round - 1, "it isn't home yet")
      hand.play()
      hand.control.landed()
      #expect(!hand.control.isOut && hand.questions == round)
    }
  }

  @Test func withoutADragItComesOutPausesAndIsPressedIn() {
    let hand = Hand()
    hand.control.pullOut()
    #expect(hand.control.isOut && hand.control.isUp && hand.outs == 1)
    #expect(hand.drawn.cartridge.lift == 0, "it rises from where it is")
    hand.play()
    #expect(hand.drawn.cartridge.lift == 1 && hand.questions == 0)
    hand.control.pullOut()
    #expect(hand.outs == 1, "it is out already")
    hand.control.activate()
    hand.play()
    #expect(!hand.control.isOut && hand.questions == 1 && hand.knocks == 1)
    hand.isAsking = true
    hand.control.pullOut()
    #expect(!hand.control.isOut, "not under the question")
  }

  @Test func aCartridgeTakenHoldOfAsItLandsStaysIn() {
    let hand = Hand()
    hand.pullOut()
    hand.control.pressIn()
    hand.control.grab(at: 0, points: 10)
    hand.play()
    #expect(hand.questions == 1)
    hand.control.pull(to: -40)
    hand.control.letGo()
    hand.play()
    #expect(!hand.control.isOut && hand.outs == 1 && hand.questions == 1)
  }

  /// It takes a moment before the question covers the screen.
  @Test func aFingerUnderTheQuestionTakesHoldOfNothing() {
    let hand = Hand()
    hand.pullOut()
    hand.control.pressIn()
    hand.play()
    hand.isAsking = true
    hand.pull(40)
    #expect(!hand.control.isUp && !hand.control.isOut)
    hand.isAsking = false
    hand.control.pull(to: -60)
    hand.control.letGo()
    hand.play()
    #expect(!hand.control.isOut && hand.outs == 1 && hand.questions == 1, "nor once it is answered")
    hand.pullOut()
    #expect(hand.control.isOut && hand.outs == 2, "a new finger does")
  }

  @Test func theRightStickPressesItInOnlyWhenItIsOut() {
    var input = InputMixer()
    input.pad(PadState(pressed: [.r3]), map: .nintendo)
    let hand = Hand()
    hand.control.obey(input.actions)
    hand.play()
    #expect(hand.questions == 0)
    hand.pullOut()
    input.pad(PadState(pressed: [.east]), map: .nintendo)
    hand.control.obey(input.actions)
    hand.play()
    #expect(hand.control.isOut)
    input.pad(PadState(pressed: [.r3]), map: .nintendo)
    hand.control.obey(input.actions)
    hand.play()
    #expect(!hand.control.isOut && hand.questions == 1)
  }

  @Test func voiceOverAsksWhileItIsInAndPressesItInWhenItIsOut() {
    let hand = Hand()
    hand.control.activate()
    #expect(hand.questions == 1 && hand.outs == 0)
    hand.play()
    #expect(hand.questions == 1)
    hand.pullOut()
    hand.control.activate()
    #expect(hand.questions == 1)
    hand.play()
    #expect(!hand.control.isOut && hand.questions == 2)
  }

  /// Voice Control and Switch Control can choose the cartridge while a finger has it.
  @Test func askingEndsAPullThatBeganBefore() {
    let hand = Hand()
    hand.pull(40)
    hand.control.activate()
    #expect(hand.questions == 1 && !hand.control.isUp)
    hand.control.pull(to: -60)
    hand.control.letGo()
    hand.play()
    #expect(!hand.control.isOut && hand.outs == 0 && hand.questions == 1)
  }

  // MARK: The knock

  @Test func itKnocksOnceForEachTimeItSeats() {
    let hand = Hand()
    hand.control.landed()
    hand.play()
    #expect(hand.knocks == 0, "none at launch")
    for round in 1...2 {
      hand.pullOut()
      #expect(hand.knocks == round - 1, "none as it comes out")
      hand.control.pressIn()
      #expect(hand.knocks == round - 1, "it isn't home yet")
      hand.play()
      hand.control.landed()
      #expect(hand.knocks == round && hand.questions == round)
    }
  }

  /// A nudge of the dock comes without one. So does a cartridge that hardly rose.
  @Test(arguments: [1, 2, 3, 4, 6, 8] as [CGFloat]) func aShortPullKnocksJustAsTheDockDips(points: CGFloat) {
    let hand = Hand()
    hand.control.grab(at: 0, points: 10)
    hand.control.pull(to: -10)
    hand.control.pull(to: -points)
    hand.control.letGo()
    hand.play()
    #expect(!hand.control.isOut && hand.questions == 0)
    #expect(hand.knocks == (points > 3.3 ? 1 : 0))
    #expect(hand.knockedAt.first.map { $0 + 1 } == hand.dips.first, "the next picture is the first to show it")
  }

  @Test func aFingerThatTakesItBackOnItsWayHomeIsNotKnockedAt() {
    let hand = Hand()
    hand.pullOut()
    hand.control.pressIn()
    hand.play(3)
    hand.pull(40)
    hand.control.letGo()
    hand.play()
    #expect(hand.control.isOut && hand.knocks == 0)
  }

  @Test(arguments: Place.allCases) func leavingAndComingBackNeverKnocks(from place: Place) {
    let hand = Hand()
    if place == .inTheHand { hand.pull(8) } else { hand.pullOut() }
    if place == .onItsWayIn || place == .underTheQuestion { hand.control.pressIn() }
    if place == .underTheQuestion { hand.play() }
    let before = hand.knocks
    hand.control.putHome()
    hand.play()
    // The screen starts again from what the control says.
    hand.drawn.cartridge = hand.control.seat
    let dips = hand.dips
    hand.play()
    #expect(hand.knocks == before && hand.dips == dips)
  }

  enum Place: CaseIterable { case inTheHand, out, onItsWayIn, underTheQuestion }

  @Test(arguments: Place.allCases) func leavingPutsItHomeWithoutAnotherQuestion(from place: Place) {
    let hand = Hand()
    if place == .inTheHand { hand.pull(40) } else { hand.pullOut() }
    if place == .onItsWayIn || place == .underTheQuestion { hand.control.pressIn() }
    if place == .underTheQuestion { hand.play() }
    let asked = hand.questions
    #expect(asked == (place == .underTheQuestion ? 1 : 0))
    hand.control.putHome()
    hand.play()
    hand.control.pull(to: -100)
    hand.control.letGo()
    hand.play()
    #expect(!hand.control.isOut && !hand.control.isUp && hand.questions == asked)
  }

  /// The finger is still down when the phone turns, and when a controller comes.
  @Test(arguments: [false, true]) func aTurnOrAControllerEndsAPullWithoutAChoice(isController: Bool) {
    let hand = Hand()
    func interrupt() {
      if isController { hand.control.controllerChanged() } else { hand.control.cancelPull() }
      hand.control.pull(to: 100)
      hand.control.letGo()
      hand.play()
    }
    hand.pull(40)
    #expect(hand.control.isUp)
    interrupt()
    #expect(!hand.control.isUp && !hand.control.isOut && hand.outs == 0 && hand.questions == 0)
    hand.pullOut()
    hand.pull(-40)
    #expect(!hand.control.isUp)
    interrupt()
    #expect(hand.control.isUp && hand.control.isOut && hand.questions == 0, "back where it was")
  }

  @Test func oneFingerPullsWhileAnotherHoldsAKey() throws {
    let (folder, hand, layout) = (Folder(), Hand(), Screen.tall.layout())
    let session = try GameSession(game: Data(homebrew), files: folder.files)
    hand.control.onOut = { session.pause(.out) }
    session.resume()
    var fingers = TouchTracker(layout: layout)
    let key = try #require(layout.keys.first { $0.key == .a }).touch.centre, start = layout.cartridge.centre
    fingers.began(1, at: key)
    fingers.began(2, at: start)
    session.input.touch(fingers.keys, at: 1)
    hand.control.grab(at: start.y, points: layout.liftPoints(isAttached: false))
    // Down over the keys first, then far up.
    for y in stride(from: 300, through: -100, by: -20) as StrideThrough<CGFloat> {
      fingers.moved(2, to: CGPoint(x: start.x, y: start.y + y))
      hand.control.pull(to: start.y + y)
      session.input.touch(fingers.keys, at: 1)
      #expect(session.input.keys(at: 2) == .a && session.state == .playing)
    }
    hand.control.letGo()
    #expect(session.state == .paused(.out))
    #expect(session.input.keys(at: 2).isEmpty, "the finger on A is still down, and holds nothing")
  }

  // MARK: Beside a real controller

  @Test func theFirstTouchOnlyBringsTheDockUpForThreeSeconds() async throws {
    let hand = Hand(isAttached: true)
    #expect(!hand.control.touch() && hand.control.isPeeking)
    try await waitUntil { hand.time.ends == [103] }
    hand.time.now = 102
    #expect(hand.control.touch() && hand.control.isPeeking)
    // Each touch starts the three seconds again, and the earlier wait is over.
    try await waitUntil { hand.time.ends == [105] }
    hand.time.now = 105
    try await waitUntil { !hand.control.isPeeking }
    #expect(hand.control.timesShown == 1)
  }

  @Test func theDockStaysWhileItIsTouchedAndWhileTheCartridgeIsOut() async throws {
    let hand = Hand(isAttached: true)
    _ = hand.control.touch()
    hand.control.holdRoundKey(true)
    hand.time.now += 60
    #expect(hand.control.touch(), "it is still up")
    hand.pullOut()
    hand.control.holdRoundKey(false)
    hand.time.now += 60
    #expect(hand.control.touch() && hand.control.isPeeking)
    hand.control.pressIn()
    hand.play()
    #expect(hand.control.isPeeking)
    hand.time.now += 3.1
    try await waitUntil { !hand.control.isPeeking }
  }

  @Test func nothingWaitsForAControlThatIsGone() async throws {
    var hand: Hand? = Hand(isAttached: true)
    let time = try #require(hand).time
    _ = hand?.control.touch()
    try await waitUntil { time.ends.count == 1 }
    hand = nil
    try await waitUntil { time.ends.isEmpty }
  }

  @Test func aControllerThatComesOrGoesHidesTheDockAgain() {
    let hand = Hand(isAttached: true)
    _ = hand.control.touch()
    hand.control.controllerChanged()
    #expect(!hand.control.isPeeking && !hand.control.touch())
  }

  @Test func pressingInWhileHomeDoesNothing() {
    let hand = Hand()
    var moves = 0
    hand.control.onMove = { _ in moves += 1 }
    hand.control.pressIn()
    #expect(moves == 0 && !hand.control.isOut && !hand.control.isUp && hand.questions == 0)
  }
}
