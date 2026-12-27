import CartridgeKit
import Foundation
import Testing

@MainActor private final class PretendPads: PadSource {
  var report: @MainActor (PadEvent) -> Void = { _ in }
  func start(_ report: @escaping @MainActor (PadEvent) -> Void) { self.report = report }
}

/// Time that passes only when told to.
@MainActor private final class Time {
  var now = 100.0
  private(set) var waits = 0

  func sleep(until end: Double) async {
    waits += 1
    defer { waits -= 1 }
    while now < end, !Task.isCancelled { try? await Task.sleep(for: .milliseconds(1)) }
  }

  /// Returns once every wait that was due has ended and what followed it has run.
  func pass(_ seconds: Double) async {
    now += seconds
    for _ in 0..<20 { try? await Task.sleep(for: .milliseconds(1)) }
  }
}

/// The screen as a phone has it, with fingers and a controller.
@MainActor private struct Desk {
  let folder = Folder()
  let time = Time()
  let pads = PretendPads()
  let watcher: ControllerWatcher
  let controls: ControlsKeeper
  let menu: ControlsMenu

  init(_ screen: Screen = .tall, controller kind: String? = nil) {
    watcher = ControllerWatcher(source: pads)
    controls = ControlsKeeper(folder: folder.url)
    menu = ControlsMenu(controls: controls, controllers: watcher, now: { [time] in time.now }, sleep: time.sleep(until:))
    watcher.start()
    if let kind { pads.report(.arrived(AttachedPad(id: 1, kind: kind))) }
    show(screen)
  }

  func show(_ screen: Screen) {
    let keys = controls.settings.upright
    menu.room = ControlsMenu.Room(screen.layout(scale: keys.size, lift: keys.height))
  }

  /// What the controller holds from now on.
  func hold(_ buttons: PadButton..., stick: SIMD2<Float> = .zero, canOpen: Bool = false) {
    menu.read(PadState(pressed: Set(buttons), stick: stick), canOpen: canOpen)
  }

  /// The buttons of the controller in use.
  var map: ControllerMap { controls.settings[watcher.active?.kind ?? ""] }

  func tap(_ button: PadButton) {
    hold(button)
    hold()
  }
}

private let small = Screen(375, 667, Insets(top: 20))

@MainActor @Suite struct ControlsMenuTests {
  @Test func theTrayButtonOpensItOnlyFromAPausedGame() {
    let desk = Desk(controller: "Xbox One")
    desk.hold(.l2)
    #expect(!desk.menu.isOpen, "that press paused the game")
    desk.hold(.l2, canOpen: true)
    #expect(!desk.menu.isOpen, "still the same press")
    desk.hold()
    desk.hold(.l2, canOpen: true)
    #expect(desk.menu.isOpen)
    desk.menu.close()
    desk.hold(.l2, .up, canOpen: true)
    #expect(!desk.menu.isOpen, "a button held since is no new press")
  }

  @Test func whatIsHeldAsItOpensPressesNothing() {
    let desk = Desk(controller: "Xbox One")
    desk.hold(.south, .up)
    desk.menu.open()
    desk.hold(.south, .up)
    #expect(desk.menu.isOpen && desk.menu.focus == .haptics)
    #expect(desk.controls.settings.haptics, "the A held since before did nothing")
    desk.hold()
    desk.tap(.south)
    #expect(!desk.controls.settings.haptics, "a new press does")
  }

  @Test func theScreenListsWhatCanBeSetHere() {
    #expect(Desk().menu.rows == [.done, .size, .height, .haptics, .reset])
    let beside = Desk(controller: "DualSense").menu.rows
    #expect(!beside.contains(.size) && !beside.contains(.height), "no keys on the screen to set")
  }

  /// The height that has no room at the default size has some at a smaller one.
  @Test func theHeightRowStaysWhileTheSizeChanges() {
    let desk = Desk(small)
    #expect(desk.menu.rows.contains(.height))
    #expect(desk.menu.range(.height) == nil, "no room at this size")
    let sizes = desk.menu.range(.size)!
    desk.menu.set(.size, to: sizes.lowerBound)
    desk.show(small)
    #expect(desk.menu.rows.contains(.height))
    #expect(desk.menu.range(.height) != nil)
    desk.menu.set(.size, to: sizes.upperBound)
    desk.show(small)
    #expect(desk.menu.rows.contains(.height) && desk.menu.range(.height) == nil)
  }

  @Test func theHeightRowIsLeftOutWhereNoSizeHasRoom() {
    var room = ControlsMenu.Room(Screen.tall.layout())
    (room.heights, room.canSetHeight) = (nil, false)
    let desk = Desk()
    desk.menu.room = room
    #expect(desk.menu.rows == [.done, .size, .haptics, .reset])
    room.sizes = nil
    desk.menu.room = room
    #expect(desk.menu.rows == [.done, .haptics])
  }

  @Test func aSizeShownInsideItsEndsStaysAsStored() {
    let desk = Desk(small)
    let sizes = desk.menu.range(.size)!
    #expect(sizes.upperBound < 1)
    #expect(desk.menu.value(.size) == sizes.upperBound)
    desk.menu.set(.size, to: desk.menu.value(.size))
    #expect(desk.controls.settings.upright.size == 1, "nobody moved it")
    desk.menu.set(.size, to: sizes.lowerBound)
    #expect(desk.controls.settings.upright.size == sizes.lowerBound)
  }

  @Test func eachWayOfHoldingThePhoneIsSetAndResetApart() {
    let desk = Desk()
    desk.menu.set(.size, to: 1.1)
    desk.show(.approvedSideways)
    desk.menu.set(.size, to: 1.05)
    desk.menu.set(.height, to: 1)
    #expect(desk.controls.settings.upright.size == 1.1 && desk.controls.settings.upright.height == 0.5)
    #expect(desk.controls.settings.sideways.size == 1.05)
    desk.menu.reset()
    #expect(desk.controls.settings.sideways == ControlSettings.Keys())
    #expect(desk.controls.settings.upright.size == 1.1)
  }

  @Test func eachPushMovesTheFocusOneRow() {
    let desk = Desk(controller: "DualSense")
    desk.menu.open()
    #expect(desk.menu.focus == .haptics)
    desk.tap(.up)
    #expect(desk.menu.focus == .done)
    desk.tap(.up)
    #expect(desk.menu.focus == .done, "there is nothing above")
    desk.hold(stick: [0.1, -0.9])
    desk.hold()
    #expect(desk.menu.focus == .haptics)
    for _ in 0..<20 { desk.tap(.down) }
    #expect(desk.menu.focus == .reset, "nor below the last")
  }

  @Test func aWaveringStickStepsOnce() {
    let desk = Desk(controller: "DualSense")
    desk.menu.open()
    for push in [0.4, 0.3, 0.4, 0.3, 0.4] as [Float] { desk.hold(stick: [push, 0]) }
    desk.controls.settings.haptics = false
    desk.hold(stick: [0.3, 0])
    desk.hold(stick: [0.4, 0])
    #expect(!desk.controls.settings.haptics, "it never came back to the middle")
    desk.hold()
    desk.hold(stick: [0.4, 0])
    #expect(desk.controls.settings.haptics)
  }

  @Test func aPushHeldDownGoesOnStepping() async throws {
    let desk = Desk(controller: "DualSense")
    desk.menu.open()
    desk.tap(.up)
    desk.hold(.down)
    #expect(desk.menu.focus == .haptics)
    desk.menu.focus = .done
    await desk.time.pass(0.3)
    #expect(desk.menu.focus == .done, "not at once")
    await desk.time.pass(0.2)
    try await waitUntil { desk.menu.focus == .haptics }
    desk.menu.focus = .done
    await desk.time.pass(0.2)
    try await waitUntil { desk.menu.focus == .haptics }
    desk.hold()
    desk.menu.focus = .done
    await desk.time.pass(1)
    #expect(desk.menu.focus == .done, "not once it is let go")
    try await waitUntil { desk.time.waits == 0 }
  }

  @Test(arguments: [true, false]) func nothingStepsAfterItIsLeftOrClosed(isClosed: Bool) async throws {
    let desk = Desk(controller: "DualSense")
    desk.menu.open()
    desk.hold(.up)
    desk.menu.focus = .haptics
    if isClosed { desk.menu.close() } else { desk.menu.rest() }
    await desk.time.pass(1)
    #expect(desk.menu.isOpen == !isClosed)
    try await waitUntil { desk.time.waits == 0 }
  }

  @Test func leftAndRightTurnHapticsOffAndOn() {
    let desk = Desk(controller: "DualSense")
    desk.menu.open()
    desk.tap(.left)
    desk.tap(.left)
    #expect(!desk.controls.settings.haptics)
    desk.tap(.right)
    #expect(desk.controls.settings.haptics)
  }

  /// The button that is A presses and the button that is B goes back, wherever this controller has them.
  @Test(arguments: [("DualSense", PadButton.east, PadButton.south), ("Xbox One", .south, .east)])
  func aPressesAndBGoesBack(kind: String, a: PadButton, b: PadButton) {
    let desk = Desk(controller: kind)
    desk.menu.open()
    desk.tap(a)
    #expect(!desk.controls.settings.haptics && desk.menu.isOpen)
    desk.tap(.up)
    desk.tap(a)
    #expect(!desk.menu.isOpen, "A on Done")
    desk.menu.open()
    desk.tap(b)
    #expect(!desk.menu.isOpen)
  }

  /// A key or button held as it opens or closes presses nothing in the game until it is let go.
  @Test func openingAndClosingLeaveNothingHeld() throws {
    let desk = Desk()
    let session = try GameSession(game: Data(homebrew), files: desk.folder.files)
    desk.menu.letGo = { session.input.holdUntilReleased() }
    func hold(_ keys: KeySet, _ buttons: PadButton...) {
      session.input.touch(keys, at: 1)
      session.input.pad(PadState(pressed: Set(buttons)), map: .xbox)
    }
    hold(.right, .south)
    desk.menu.open()
    #expect(session.input.keys(at: 2).isEmpty, "as it opens")
    hold([])
    hold(.l, .east)
    desk.menu.close()
    #expect(session.input.keys(at: 2).isEmpty, "as it closes")
    hold([])
    hold(.right)
    #expect(session.input.keys(at: 2) == .right, "a new press counts")
  }

  /// The screen rebuilds what it tracks for the new keys, so a finger that stayed down holds none of them.
  @Test func aSizeChangedUnderAFingerLeavesNoKeyHeld() throws {
    let desk = Desk()
    let session = try GameSession(game: Data(homebrew), files: desk.folder.files)
    desk.menu.letGo = { session.input.holdUntilReleased() }
    session.resume()
    let small = Screen.approved.layout()
    let a = CGPoint(x: small.keys[0].touch.midX, y: small.keys[0].touch.midY)
    var finger = TouchTracker(layout: small)
    finger.began(1, at: a)
    session.input.touch(finger.keys, at: 1)
    session.pause(.person)
    desk.menu.open()
    desk.menu.set(.size, to: 1.1)
    finger = TouchTracker(layout: Screen.approved.layout(scale: 1.1))
    session.input.touch(finger.keys, at: 2)
    desk.menu.close()
    session.resume()
    finger.moved(1, to: a)
    session.input.touch(finger.keys, at: 3)
    #expect(session.input.keys(at: 4).isEmpty)
  }
}

@MainActor @Suite struct ButtonChangeTests {
  private let a = ControllerMap.Job.key(.a), r = ControllerMap.Job.key(.r)

  /// A Nintendo-order controller with the screen open.
  private func desk(_ kind: String = "DualSense") -> Desk {
    let desk = Desk(controller: kind)
    desk.menu.open()
    return desk
  }

  @Test func theButtonRowsBelongToTheControllerInUse() {
    #expect(
      desk().menu.rows == [.done, .haptics, .xbox]
        + [.a, .b, .select, .start, .right, .left, .up, .down, .r, .l].map { .button(.key($0)) }
        + [.button(.action(.fast)), .button(.action(.loadVersion)), .button(.action(.tray)), .reset])
    #expect(!Desk().menu.rows.contains(.xbox))
  }

  @Test(arguments: [PadButton.west, .menu, .down, .south]) func theNextNewPressIsTakenWhateverItIs(button: PadButton) {
    let desk = desk()
    desk.menu.focus = .button(a)
    // This controller's A, which chooses the row and is still down.
    desk.hold(.east)
    #expect(desk.menu.waiting == a)
    desk.hold(.east)
    #expect(desk.menu.waiting == a, "the press that chose is not the one")
    desk.hold()
    desk.tap(button)
    #expect(desk.menu.waiting == nil && desk.menu.isOpen)
    #expect(desk.menu.focus == .button(a), "it was not a way to move")
    #expect(desk.map.button(for: a) == button)
  }

  @Test func aStickIsNoButton() {
    let desk = desk()
    desk.menu.choose(a)
    desk.hold(stick: [0, -1])
    #expect(desk.menu.waiting == a && desk.menu.focus == .button(a), "nor did it move")
  }

  @Test func aButtonInUseSwapsAndSaysWhatItWas() throws {
    let desk = desk()
    desk.pads.report(.arrived(AttachedPad(id: 2, kind: "DualSense", names: [.r1: "R1", .east: "Circle"])))
    desk.menu.choose(a)
    desk.tap(.r1)
    #expect(desk.map.button(for: a) == .r1 && desk.map.button(for: r) == .east)
    let swap = try #require(desk.menu.swaps.first)
    #expect(swap == ControlsMenu.Swap(button: .r1, had: r, nowOn: .east))
    #expect(desk.menu.words(for: swap) == "R1 was R. R is now on Circle.")
    desk.menu.choose(a)
    #expect(desk.menu.swaps.isEmpty, "the news goes as the next change starts")
    desk.tap(.r1)
    #expect(desk.menu.swaps.isEmpty, "it did that already")
  }

  @Test func noPressForFiveSecondsLeavesItAsItWas() async throws {
    let desk = desk()
    desk.menu.choose(a)
    await desk.time.pass(4.9)
    #expect(desk.menu.waiting == a)
    await desk.time.pass(0.2)
    try await waitUntil { desk.menu.waiting == nil }
    desk.tap(.west)
    #expect(desk.map.button(for: a) == .east)
  }

  @Test func eachNewWaitHasItsOwnFiveSeconds() async {
    let desk = desk()
    desk.menu.choose(a)
    await desk.time.pass(4)
    desk.menu.choose(r)
    await desk.time.pass(2)
    #expect(desk.menu.waiting == r)
  }

  enum End: CaseIterable { case cancel, close, leave, unplug, otherPad }

  @Test(arguments: End.allCases) func theWaitEndsAndNothingChanges(end: End) async throws {
    let desk = desk()
    desk.menu.choose(a)
    switch end {
    case .cancel: desk.menu.cancel()
    case .close: desk.menu.close()
    case .leave: desk.menu.rest()
    case .unplug:
      desk.pads.report(.left(1))
      desk.menu.read(nil, canOpen: false)
      #expect(!desk.menu.rows.contains(.button(a)), "the rows go")
    case .otherPad:
      desk.pads.report(.arrived(AttachedPad(id: 2, kind: "Xbox One")))
      desk.menu.read(PadState(), canOpen: false)
    }
    #expect(desk.menu.waiting == nil)
    desk.tap(.west)
    #expect(desk.controls.settings == ControlSettings())
    await desk.time.pass(6)
    try await waitUntil { desk.time.waits == 0 }
  }

  @Test func xboxOrderSwapsWhichOfTheTwoIsA() {
    let desk = desk()
    #expect(!desk.menu.isXboxOrder)
    desk.menu.focus = .xbox
    desk.tap(.east)
    #expect(desk.menu.isXboxOrder)
    #expect(desk.map.button(for: a) == .south && desk.map.button(for: .key(.b)) == .east)
    #expect(desk.menu.swaps.isEmpty, "A and B changed places, which the switch says")
    desk.tap(.left)
    #expect(desk.map == .nintendo)
    desk.tap(.right)
    #expect(desk.map == .xbox)
    #expect(Desk(controller: "Xbox One").menu.isXboxOrder, "as it comes")
  }

  @Test func turningXboxOrderOnAfterAChangeByHandSwapsAndSaysSo() {
    let desk = desk()
    desk.menu.choose(a)
    desk.tap(.west)
    desk.menu.choose(r)
    desk.tap(.south)
    #expect(!desk.menu.isXboxOrder)
    desk.menu.isXboxOrder = true
    #expect(desk.menu.isXboxOrder)
    // R had the bottom button, and takes the one A had.
    #expect(desk.map.button(for: r) == .west)
    #expect(desk.menu.swaps == [ControlsMenu.Swap(button: .south, had: r, nowOn: .west)])
  }

  @Test func eachKindKeepsItsOwnButtonsAndResetGivesOneKindItsOwnBack() {
    let desk = desk()
    desk.menu.choose(a)
    desk.tap(.west)
    desk.pads.report(.left(1))
    desk.pads.report(.arrived(AttachedPad(id: 2, kind: "Xbox One")))
    #expect(desk.map == .xbox)
    desk.menu.choose(a)
    desk.tap(.north)
    desk.pads.report(.left(2))
    desk.pads.report(.arrived(AttachedPad(id: 3, kind: "DualSense")))
    #expect(desk.map.button(for: a) == .west, "plugged in again")
    desk.controls.settings.upright.size = 0.9
    desk.menu.reset()
    #expect(desk.map == .nintendo)
    #expect(desk.controls.settings["Xbox One"].button(for: a) == .north)
    #expect(desk.controls.settings.upright.size == 0.9, "the keys on the screen are another matter")
  }

  /// A button that changes its job while it is down does neither job until it is let go.
  @Test func aButtonGivenAJobWhileDownDoesNothingUntilLetGo() throws {
    let desk = desk()
    let session = try GameSession(game: Data(homebrew), files: desk.folder.files)
    desk.menu.letGo = { session.input.holdUntilReleased() }
    func hold(_ buttons: PadButton...) {
      let state = PadState(pressed: Set(buttons))
      session.input.pad(state, map: desk.map)
      desk.menu.read(state, canOpen: false)
    }
    desk.menu.choose(a)
    hold(.r2)
    #expect(session.input.actions.isEmpty)
    hold(.r2)
    #expect(session.input.keys(at: 1).isEmpty && session.input.actions.isEmpty)
    hold()
    hold(.r2)
    #expect(session.input.keys(at: 2) == .a)
    hold()
    // The same by the switch, under a button that does nothing until the switch makes it B.
    hold(.east)
    desk.menu.isXboxOrder = true
    #expect(desk.menu.isOpen && desk.map.button(for: .key(.b)) == .east)
    hold(.east)
    #expect(session.input.keys(at: 3).isEmpty)
    hold()
    // Only the game hears this one, since B would also close the screen.
    session.input.pad(PadState(pressed: [.east]), map: desk.map)
    #expect(session.input.keys(at: 4) == .b)
  }
}

/// A or B moved onto a D-pad direction, and controllers that lack buttons.
@MainActor @Suite struct ControllerFaultTests {
  private let a = ControllerMap.Job.key(.a), b = ControllerMap.Job.key(.b), r = ControllerMap.Job.key(.r)
  private let tray = ControllerMap.Job.action(.tray)

  private func desk(_ kind: String = "DualSense", buttons: Set<PadButton> = Set(PadButton.allCases)) -> Desk {
    let desk = Desk()
    desk.pads.report(.arrived(AttachedPad(id: 1, kind: kind, buttons: buttons)))
    desk.menu.open()
    return desk
  }

  /// The controller reports its D-pad and its stick apart, and only the stick is left to move with.
  @Test(arguments: [ControllerMap.Job.key(.a), .key(.b), .action(.tray)])
  func withAJobOnDownTheStickStillReachesEveryRowAndTakesItBack(job: ControllerMap.Job) {
    let desk = desk()
    desk.menu.choose(job)
    desk.tap(.down)
    #expect(desk.map.button(for: job) == .down)
    func push(_ y: Float) {
      desk.hold(stick: [0, y])
      desk.hold()
    }
    for _ in 0..<20 { push(1) }
    #expect(desk.menu.focus == .done && desk.menu.isOpen)
    var seen: [ControlsMenu.Row] = [.done]
    while desk.menu.isOpen, desk.menu.focus != .reset, seen.count < 30 {
      push(-1)
      seen.append(desk.menu.focus)
    }
    #expect(seen == desk.menu.rows)
    desk.tap(desk.map.button(for: a)!)
    #expect(desk.map == .nintendo, "Reset, by the controller alone")
  }

  @Test(arguments: [PadButton.up, .down, .left, .right]) func aStickPushOnThePausedGameNeverOpensIt(way: PadButton) {
    let desk = Desk(controller: "DualSense")
    desk.controls.settings["DualSense"].give(way, to: tray)
    desk.hold(stick: way == .up ? [0, 1] : way == .down ? [0, -1] : way == .left ? [-1, 0] : [1, 0], canOpen: true)
    #expect(!desk.menu.isOpen)
    desk.hold()
    desk.hold(way, canOpen: true)
    #expect(desk.menu.isOpen, "the button itself does")
  }

  @Test func aDiagonalPushKeepsItsWayUntilTheOtherIsClearlyStronger() {
    let desk = desk()
    desk.hold(stick: [0.6, -0.62])
    #expect(desk.menu.focus == .xbox, "down, which is a touch stronger")
    for stick in [[0.62, -0.6], [0.6, -0.62], [0.62, -0.6]] as [SIMD2<Float>] { desk.hold(stick: stick) }
    #expect(desk.menu.focus == .xbox && !desk.menu.isXboxOrder, "one push, one way")
    desk.hold(stick: [0.9, -0.4])
    #expect(desk.menu.isXboxOrder, "clearly across now")
  }

  @Test func choosingARowStopsTheStepping() async throws {
    let desk = desk()
    desk.hold(.down)
    desk.menu.choose(a)
    try await waitUntil { desk.time.waits == 1 }
    await desk.time.pass(1)
    #expect(desk.menu.focus == .button(a), "the row that waits is the marked one")
  }

  @Test func aButtonThisControllerLacksShowsAsNone() {
    let desk = desk(buttons: Set(PadButton.allCases).subtracting([.options, .r3]))
    #expect(desk.menu.button(for: .key(.select)) == nil)
    #expect(desk.menu.button(for: .action(.loadVersion)) == nil)
    #expect(desk.menu.button(for: a) == .east)
  }

  @Test func aSwapWithAMissingButtonLeavesTheOtherJobWithNone() throws {
    let desk = desk(buttons: Set(PadButton.allCases).subtracting([.options]))
    desk.menu.choose(.key(.select))
    desk.tap(.r1)
    #expect(desk.menu.button(for: .key(.select)) == .r1)
    #expect(desk.menu.button(for: r) == nil)
    #expect(desk.map.button(for: r) == nil, "nothing is put on the missing button")
    let swap = try #require(desk.menu.swaps.first)
    #expect(desk.menu.words(for: swap) == "R1 was R. R has no button now.")
    desk.menu.reset()
    #expect(desk.map == .nintendo)
    desk.menu.isXboxOrder = true
    #expect(desk.map == .xbox)
  }

  @Test(arguments: [(ControllerMap.Job.key(.a), PadButton.east), (.key(.b), .south)])
  func aOrBTakenForAJobWithNoButtonGetsAFreeOne(job: ControllerMap.Job, its: PadButton) throws {
    let desk = desk(buttons: Set(PadButton.allCases).subtracting([.options]))
    desk.menu.choose(.key(.select))
    desk.tap(its)
    #expect(desk.menu.button(for: job) == .west)
    let (swap, name) = (try #require(desk.menu.swaps.first), ControlsMenu.title(job))
    #expect(desk.menu.words(for: swap) == "\(its.rawValue.capitalized) was \(name). \(name) is now on West.")
    for _ in 0..<30 where desk.menu.focus != .reset {
      desk.hold(stick: [0, -1])
      desk.hold()
    }
    desk.tap(try #require(desk.menu.button(for: a)))
    #expect(desk.map == .nintendo, "Reset, by the controller alone")
  }

  @Test func turningXboxOrderOnSaysEveryJobThatMoved() {
    let desk = desk()
    for (job, button) in [(a, PadButton.west), (b, .north), (r, .south), (.key(.l), .east)] {
      desk.menu.choose(job)
      desk.tap(button)
    }
    desk.menu.isXboxOrder = true
    #expect(
      desk.menu.swaps == [
        ControlsMenu.Swap(button: .south, had: r, nowOn: .west),
        ControlsMenu.Swap(button: .east, had: .key(.l), nowOn: .north),
      ])
  }
}
