import CartridgeKit
import Testing

/// What the Controls screen says and shows by itself.
@MainActor @Suite struct ControlsNewsTests {
  private let a = ControllerMap.Job.key(.a), b = ControllerMap.Job.key(.b), r = ControllerMap.Job.key(.r)

  private func desk(without missing: Set<PadButton> = [], _ start: (Desk) -> Void = { _ in }) -> Desk {
    let desk = Desk()
    attach(1, to: desk, without: missing)
    start(desk)
    desk.menu.open()
    return desk
  }

  private func attach(_ id: Int, to desk: Desk, without missing: Set<PadButton>) {
    let buttons = Set(PadButton.allCases).subtracting(missing)
    desk.pads.report(.arrived(AttachedPad(id: id, kind: "DualSense", buttons: buttons)))
  }

  @Test func theWaitSaysWhichKeyItIsForAndWhichButtonItGot() {
    let desk = desk()
    desk.menu.choose(a)
    #expect(desk.menu.sayings == ["Press a button for A."])
    desk.tap(.west)
    #expect(desk.menu.sayings == ["A is now on West."])
    desk.menu.choose(b)
    #expect(desk.menu.sayings == ["Press a button for B."])
    desk.tap(.r1)
    #expect(desk.menu.sayings == ["B is now on R1.", "R1 was R. R is now on South."])
    desk.menu.close()
    #expect(desk.menu.sayings.isEmpty)
  }

  @Test func theWaitSaysThatNothingWasPressedInTime() async throws {
    let desk = desk(without: [.options])
    for (job, end) in [(a, "A is still on East."), (.key(.select), "Select still has no button.")] {
      desk.menu.choose(job)
      await desk.time.pass(5.1)
      try await waitUntil { desk.menu.waiting == nil }
      #expect(desk.menu.sayings == ["No button was pressed. \(end)"])
    }
  }

  @Test func aWaitThePlayerEndsSaysNothingMore() {
    let desk = desk()
    for end in [desk.menu.cancel, desk.menu.rest, desk.menu.close] {
      desk.menu.open()
      desk.menu.choose(a)
      end()
      #expect(desk.menu.sayings.isEmpty)
    }
  }

  @Test func newsStaysInViewUntilTheNextPush() {
    let desk = desk()
    #expect(!desk.menu.isNewsInView)
    desk.menu.choose(a)
    desk.tap(.west)
    #expect(!desk.menu.isNewsInView, "nothing else moved")
    desk.menu.choose(a)
    desk.tap(.r1)
    #expect(desk.menu.isNewsInView)
    let row = desk.menu.focus
    desk.tap(.left)
    #expect(!desk.menu.isNewsInView && desk.menu.focus == row, "any push, also one that moves nothing")
    #expect(!desk.menu.swaps.isEmpty, "it is still there to go back to")
    desk.menu.isXboxOrder = true
    #expect(desk.menu.isNewsInView == !desk.menu.swaps.isEmpty)
  }

  @Test func aRowTheFingerChoosesIsNotScrolledAwayForTheNews() {
    let desk = desk()
    desk.menu.choose(a)
    desk.tap(.r1)
    // What a tap on the haptics switch does first.
    desk.menu.focus = .haptics
    #expect(!desk.menu.isNewsInView && !desk.menu.swaps.isEmpty)
  }

  @Test(arguments: [(ControllerMap.Job.key(.a), PadButton.r3), (.key(.b), .options)])
  func aSecondControllerWithoutTheirButtonStillHasAAndB(job: ControllerMap.Job, saved: PadButton) throws {
    let desk = desk(without: [.r3, .options]) { $0.controls.settings["DualSense"].give(saved, to: job) }
    // East and South: one is free now, but the other key has the other.
    let free: PadButton = job == a ? .east : .south
    #expect(desk.menu.button(for: job) == free)
    let name = ControlsMenu.title(job), button = free.rawValue.capitalized
    #expect(desk.menu.sayings == ["\(name) had no button on this controller, so \(name) is now on \(button)."])
    #expect(desk.menu.isNewsInView)
    desk.menu.close()
    desk.menu.open()
    #expect(desk.menu.swaps.isEmpty && desk.menu.button(for: job) == free, "said once")
    #expect(desk.map.button(for: job) == saved, "the choice made on the other one is kept")
  }

  @Test func theBorrowedButtonWorksFromTheStartAndGoesWithItsController() {
    let desk = Desk()
    desk.controls.settings["DualSense"].give(.l3, to: a)
    let saved = desk.controls.settings
    attach(1, to: desk, without: [])
    #expect(desk.menu.map.button(for: a) == .l3)
    attach(2, to: desk, without: [.l3])
    #expect(desk.menu.map.button(for: a) == .east, "before Controls is ever opened")
    desk.menu.open()
    desk.menu.close()
    desk.pads.report(.left(2))
    #expect(desk.menu.map.button(for: a) == .l3)
    desk.pads.report(.left(1))
    #expect(desk.controls.settings == saved)
  }

  @Test func aChangeByHandSavesOnlyThatChange() {
    let desk = desk(without: [.l3]) { $0.controls.settings["DualSense"].give(.l3, to: a) }
    desk.menu.choose(r)
    desk.tap(.west)
    var expected = ControllerMap.nintendo
    expected.give(.l3, to: a)
    expected.give(.west, to: r)
    #expect(desk.map == expected && desk.menu.button(for: a) == .east && desk.menu.swaps.isEmpty)
    // The button that A borrows.
    desk.menu.choose(r)
    desk.tap(.east)
    expected.give(.east, to: r)
    #expect(desk.map == expected)
    #expect(desk.menu.button(for: a) == .west)
    #expect(desk.menu.sayings == ["R is now on East.", "East was A. A is now on West."])
    desk.menu.choose(a)
    desk.tap(.north)
    expected.give(.north, to: a)
    #expect(desk.map == expected && desk.menu.button(for: a) == .north, "A's own change is saved too")
  }

  /// A and B were put on L3 and R3, which this controller may lack.
  private func borrowing(_ jobs: [(ControllerMap.Job, PadButton)]) -> Desk {
    desk(without: Set(jobs.map(\.1))) {
      for (job, button) in jobs { $0.controls.settings["DualSense"].give(button, to: job) }
    }
  }

  @Test(arguments: [(ControllerMap.Job.key(.a), PadButton.east), (.key(.b), .south)])
  func theKeyWhoseButtonIsTakenGetsTheBorrowedOneAndKeepsIt(job: ControllerMap.Job, lent: PadButton) {
    let desk = borrowing([(job, .l3)])
    #expect(desk.menu.button(for: job) == lent)
    desk.menu.choose(job)
    desk.tap(.r1)
    let button = lent.rawValue.capitalized
    #expect(desk.menu.button(for: job) == .r1 && desk.menu.button(for: r) == lent)
    #expect(desk.menu.sayings.last == "R1 was R. R is now on \(button).")
    attach(2, to: desk, without: [])
    #expect(desk.menu.button(for: job) == .r1 && desk.menu.button(for: r) == lent, "on the other controller too")
  }

  @Test func withBothBorrowingTheOtherOneStaysWhereItIsOrTradesPlaces() {
    let desk = borrowing([(a, .l3), (b, .r3)])
    #expect(desk.menu.button(for: a) == .south && desk.menu.button(for: b) == .east)
    desk.menu.choose(a)
    desk.tap(.r1)
    #expect(desk.menu.button(for: r) == .south && desk.menu.button(for: b) == .east && desk.map.button(for: b) == .r3)
    let other = borrowing([(a, .l3), (b, .r3)])
    other.menu.choose(a)
    other.tap(.east)
    #expect(other.menu.button(for: a) == .east && other.menu.button(for: b) == .south)
    #expect(other.map.button(for: b) == .r3 && other.menu.sayings.last == "East was B. B is now on South.")
  }

  @Test(arguments: [false, true]) func aKeyWhoseBorrowedButtonIsTakenGetsTheOneJustFreed(alsoB: Bool) throws {
    let desk = borrowing([(a, .l3)] + (alsoB ? [(b, .r3)] : [])), lent = try #require(desk.menu.button(for: a)), others = desk.menu.button(for: b)
    let saved = desk.map.button(for: a)
    desk.menu.choose(r)
    desk.tap(lent)
    #expect(desk.menu.button(for: r) == lent && desk.menu.button(for: a) == .r1)
    #expect(desk.menu.button(for: b) == others && desk.map.button(for: a) == saved)
    #expect(desk.menu.sayings.last == "\(lent.rawValue.capitalized) was A. A is now on R1.")
  }

  @Test func pressingTheButtonAKeyBorrowsMakesItItsOwnAndMovesNothing() {
    let desk = borrowing([(a, .l3)])
    var expected = desk.map
    desk.menu.choose(a)
    desk.tap(.east)
    expected.give(.east, to: a)
    #expect(desk.map == expected && desk.menu.sayings == ["A is now on East."])
  }

  @Test func xboxOrderLeavesNoKeyWithoutAButtonWhileBBorrows() {
    let desk = desk(without: [.l3]) {
      for (job, button) in [(b, PadButton.l3), (a, .west), (r, .east)] {
        $0.controls.settings["DualSense"].give(button, to: job)
      }
    }
    #expect(desk.menu.button(for: b) == .south)
    desk.menu.isXboxOrder = true
    #expect(desk.menu.isXboxOrder && desk.menu.button(for: r) == .west)
  }

  /// A gave its button to a key that had none, and the app was opened again.
  @Test func whatIsSaidOfABorrowedButtonIsTrueOnAControllerWithEveryButton() {
    let desk = desk(without: [.options])
    desk.menu.choose(.key(.select))
    desk.tap(.east)
    desk.menu.close()
    attach(2, to: desk, without: [])
    desk.menu.open()
    #expect(desk.menu.sayings == ["A had no button on this controller, so A is now on West."])
  }

  @Test func aBorrowedButtonStaysPutWhenAnotherOneIsFreed() {
    let desk = desk(without: [.l3]) {
      $0.controls.settings["DualSense"].give(.l3, to: a)
      $0.controls.settings["DualSense"].give(.east, to: r)
    }
    #expect(desk.menu.button(for: a) == .west)
    desk.menu.choose(b)
    desk.tap(.north)
    #expect(desk.menu.button(for: a) == .west && desk.menu.swaps.isEmpty, "South is free now and comes first")
    desk.menu.reset()
    #expect(desk.map == .nintendo && desk.menu.button(for: a) == .east)
  }

  @Test func resetOnAControllerWithoutTheUsualButtonSaysWhatItBorrows() {
    let desk = desk(without: [.east])
    #expect(desk.menu.button(for: a) == .west && desk.menu.swaps.count == 1)
    desk.menu.choose(a)
    desk.tap(.north)
    desk.menu.reset()
    #expect(desk.map == .nintendo && desk.menu.button(for: a) == .west)
    #expect(desk.menu.sayings == ["A had no button on this controller, so A is now on West."])
  }

  @Test func neverTheButtonThatTheOtherOneHas() {
    // B is on A's usual button.
    let desk = desk(without: [.r3, .l3]) {
      $0.controls.settings["DualSense"].give(.l3, to: a)
      $0.controls.settings["DualSense"].give(.east, to: b)
    }
    #expect(desk.menu.button(for: b) == .east)
    #expect(desk.menu.button(for: a) == .south)
  }

  @Test func bothGetOneEachWhenBothAreMissing() {
    let desk = desk(without: [.r3, .l3]) {
      $0.controls.settings["DualSense"].give(.l3, to: a)
      $0.controls.settings["DualSense"].give(.r3, to: b)
      $0.controls.settings["DualSense"].give(.south, to: r)
    }
    #expect(desk.menu.button(for: a) == .east && desk.menu.button(for: b) == .west)
    #expect(desk.menu.swaps.count == 2)
  }

  @Test func aControllerThatArrivesWhileControlsIsOpenGetsThemToo() {
    let desk = desk { $0.controls.settings["DualSense"].give(.l3, to: a) }
    #expect(desk.menu.button(for: a) == .l3 && desk.menu.swaps.isEmpty)
    desk.pads.report(.left(1))
    desk.menu.read(nil, canOpen: false)
    attach(2, to: desk, without: [.l3])
    desk.menu.read(PadState(), canOpen: false)
    #expect(desk.menu.button(for: a) == .east && desk.menu.swaps.count == 1)
    desk.menu.read(PadState(), canOpen: false)
    #expect(desk.menu.swaps.count == 1, "the news stays")
  }

  @Test func aControllerWithEveryButtonKeepsWhatWasSaved() {
    let desk = desk { $0.controls.settings["DualSense"].give(.l3, to: a) }
    desk.menu.close()
    #expect(desk.map.button(for: a) == .l3)
  }
}
