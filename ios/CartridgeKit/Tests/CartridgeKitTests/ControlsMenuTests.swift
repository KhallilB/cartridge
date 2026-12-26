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
    #expect(Desk(controller: "DualSense").menu.rows == [.done, .haptics], "no keys on the screen to set")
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
    desk.tap(.down)
    #expect(desk.menu.focus == .haptics, "nor below")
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

  @Test func aPushHeldDownGoesOnStepping() async {
    let desk = Desk(controller: "DualSense")
    desk.menu.open()
    desk.tap(.up)
    desk.hold(.down)
    #expect(desk.menu.focus == .haptics)
    desk.menu.focus = .done
    await desk.time.pass(0.3)
    #expect(desk.menu.focus == .done, "not at once")
    await desk.time.pass(0.2)
    #expect(desk.menu.focus == .haptics)
    desk.menu.focus = .done
    await desk.time.pass(0.2)
    #expect(desk.menu.focus == .haptics, "and again")
    desk.hold()
    desk.menu.focus = .done
    await desk.time.pass(1)
    #expect(desk.menu.focus == .done, "not once it is let go")
    #expect(desk.time.waits == 0)
  }

  @Test(arguments: [true, false]) func nothingStepsAfterItIsLeftOrClosed(isClosed: Bool) async {
    let desk = Desk(controller: "DualSense")
    desk.menu.open()
    desk.hold(.up)
    desk.menu.focus = .haptics
    if isClosed { desk.menu.close() } else { desk.menu.rest() }
    await desk.time.pass(1)
    #expect(desk.menu.isOpen == !isClosed)
    #expect(desk.time.waits == 0)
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
