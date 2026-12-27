import CartridgeKit
import Foundation
import Testing

private struct Defaults: Decodable {
  let deadZone: Float
  let nintendo, xbox, actions: [String: PadButton]
}

private let up = PadState()
private func held(_ buttons: PadButton..., stick: SIMD2<Float> = .zero) -> PadState {
  PadState(pressed: Set(buttons), stick: stick)
}

@Suite struct ControllerMapTests {
  @Test func outOfTheBoxButtonsAreTheSharedOnes() throws {
    let shared: Defaults = try shared("controller-defaults")
    for (map, keys) in [(ControllerMap.nintendo, shared.nintendo), (.xbox, shared.xbox)] {
      #expect(map.keys == keys)
      #expect(map.actions == shared.actions)
      #expect(map.deadZone == shared.deadZone)
    }
  }

  @Test func aSecondJobClearsAButtonsFirst() {
    var map = ControllerMap.nintendo
    #expect(map.give(.r2, to: .key(.a)) == .action(.fast))
    #expect(map.button(for: .key(.a)) == .r2)
    #expect(map.button(for: .action(.fast)) == nil)
    #expect(map.job(of: .east) == nil, "A left its old button")
    #expect(map.give(.south, to: .action(.tray)) == .key(.b))
    #expect(map.button(for: .key(.b)) == nil)
    #expect(map.give(.south, to: .action(.tray)) == nil, "it already does that")
    #expect(map.button(for: .action(.tray)) == .south)
  }

  @Test func changedButtonsComeBackAsSaved() throws {
    var map = ControllerMap.xbox
    map.give(.west, to: .key(.a))
    map.give(.r2, to: .key(.l))
    map.deadZone = 0.5
    #expect(ControllerMap.read(try JSONEncoder().encode(map), orElse: .nintendo) == map)
  }

  @Test func buttonsFromANewerVersionKeepWhatIsKnown() {
    let saved = """
      {"keys": {"a": "west", "b": "paddle", "start": "menu", "turbo": "north", "select": 7},
       "actions": {"fast": "l1", "rewind": "r1", "tray": "touchpad"}, "deadZone": 0.4, "rumble": true}
      """
    let map = ControllerMap.read(Data(saved.utf8), orElse: .xbox)
    #expect(map.keys == ["a": .west, "b": .east, "start": .menu, "select": .options])
    #expect(map.actions == ["fast": .l1, "tray": .l2])
    #expect(map.deadZone == 0.4)
  }

  @Test func anUnreadableButtonNeverTakesOneInUse() {
    let saved = Data(#"{"keys": {"a": "paddle", "b": "east"}, "deadZone": 4}"#.utf8)
    #expect(ControllerMap.read(saved, orElse: .nintendo).keys == ["b": .east], "A's own is taken")
    let map = ControllerMap.read(saved, orElse: .xbox)
    #expect(map.keys == ["a": .south, "b": .east])
    #expect(map.actions == ControllerMap.nintendo.actions)
    #expect(map.deadZone == 0.35)
  }

  @Test(arguments: ["", #", "actions": null"#, #", "actions": []"#, #", "actions": 5"#])
  func aChosenKeyWinsWhenTheActionsCantBeRead(actions: String) {
    let map = ControllerMap.read(Data(#"{"keys": {"a": "r2"}\#(actions)}"#.utf8), orElse: .xbox)
    #expect(map.keys == ["a": .r2])
    #expect(map.actions == ["tray": .l2, "loadVersion": .r3], "Fast's own is taken")
  }

  @Test(arguments: ["", #", "keys": null"#, #", "keys": []"#, #", "keys": 5"#])
  func aChosenActionButtonWinsWhenTheKeysCantBeRead(keys: String) {
    let map = ControllerMap.read(Data(#"{"actions": {"tray": "south"}\#(keys)}"#.utf8), orElse: .xbox)
    #expect(map.actions == ["tray": .south])
    #expect(map.keys == ControllerMap.xbox.keys.filter { $0.key != "a" }, "A's own is taken")
  }

  @Test func aSavedButtonNeverDoesTwoJobs() {
    let map = ControllerMap.read(
      Data(#"{"keys": {"a": "south", "b": "south"}, "actions": {"fast": "south", "tray": "x"}}"#.utf8), orElse: .xbox)
    #expect(map.keys == ["a": .south])
    #expect(map.actions == ["tray": .l2])
  }

  @Test(arguments: ["", "{}", "[1]", #"{"keys": 3}"#])
  func buttonsThatCantBeReadGiveTheDefaults(saved: String) {
    #expect(ControllerMap.read(Data(saved.utf8), orElse: .xbox) == .xbox)
  }
}

@Suite struct ControllerInputTests {
  @Test func everyButtonPressesItsKey() throws {
    var input = InputMixer()
    for (name, key) in KeySet.names {
      input.pad(held(try #require(ControllerMap.xbox.keys[name])), map: .xbox)
      #expect(input.keys(at: 0) == key, "\(name)")
    }
    input.pad(held(.r2, .l2), map: .nintendo)
    #expect(input.keys(at: 0).isEmpty)
    #expect(input.actions == [.fast, .tray])
  }

  @Test func aWaveringStickIsNoPressButEveryKeyIs() {
    var input = InputMixer()
    input.holdUntilReleased()
    for push in [0.3, 0.4, 0.3, 0.4] as [Float] { input.pad(held(stick: [push, 0]), map: .nintendo) }
    #expect(input.keys(at: 0) == .right)
    #expect(!input.isPressed(at: 0))
    input.pad(held(.right, stick: [0.4, 0]), map: .nintendo)
    #expect(input.isPressed(at: 0), "the D-pad")
    input.pad(held(.east), map: .nintendo)
    #expect(input.isPressed(at: 0), "a button")
    input.pad(nil, map: .nintendo)
    input.keyboard(.b)
    #expect(input.isPressed(at: 0), "a typed key")
    input.keyboard([])
    input.touch(.l, at: 0)
    #expect(input.isPressed(at: 0), "a key on the screen")
  }

  @Test func stickMovesOnlyPastTheDeadZone() {
    var input = InputMixer()
    let places: [(SIMD2<Float>, KeySet)] = [
      ([0.34, 0], []), ([0.35, 0], []), ([0.36, 0], .right), ([-0.36, 0], .left), ([0, 0.36], .up),
      ([0, -0.36], .down), ([0.7, 0.7], [.right, .up]), ([0.9, 0.34], .right),
    ]
    for (stick, keys) in places {
      input.pad(held(stick: stick), map: .nintendo)
      #expect(input.keys(at: 0) == keys, "\(stick)")
    }
    input.pad(held(.up, stick: [0.5, 0]), map: .nintendo)
    #expect(input.keys(at: 0) == [.up, .right], "the D-pad and the stick join")
  }

  @Test func screenControllerAndKeyboardJoin() {
    var input = InputMixer()
    input.touch(.b, at: 0)
    input.pad(held(.east), map: .nintendo)
    input.keyboard(.left)
    #expect(input.keys(at: 0) == [.a, .b, .left])
    input.pad(nil, map: .nintendo)
    input.keyboard([])
    #expect(input.keys(at: 0) == .b)
  }

  @Test func aQuickTapStillReachesTheGame() {
    var input = InputMixer()
    input.touch(.a, at: 1)
    input.touch([], at: 1.010)
    #expect(input.keys(at: 1.079) == .a)
    #expect(input.keys(at: 1.081).isEmpty)

    input.touch(.a, at: 2)
    #expect(input.keys(at: 2.5) == .a, "a held key stays down")
    input.touch(.b, at: 2.6)
    #expect(input.keys(at: 2.6) == .b, "and lets go at once after a long press")
  }

  @Test func pullingOutTheControllerLeavesNothingPressed() {
    var input = InputMixer()
    input.pad(held(.east, .r2, stick: [1, 0]), map: .nintendo)
    input.pad(nil, map: .nintendo)
    #expect(input.keys(at: 0).isEmpty)
    #expect(input.actions.isEmpty)
  }

  @Test func afterAPauseAHeldButtonWaitsForANewPress() {
    var input = InputMixer()
    input.pad(held(.east, .r2), map: .nintendo)
    input.touch(.b, at: 0)
    input.holdUntilReleased()
    #expect(input.keys(at: 0).isEmpty)
    #expect(input.actions.isEmpty)

    input.pad(held(.east, .south), map: .nintendo)
    #expect(input.keys(at: 0.1).isEmpty, "one more button isn't letting go")
    input.pad(up, map: .nintendo)
    input.pad(held(.east), map: .nintendo)
    #expect(input.keys(at: 0.2) == .a, "the finger on B still waits")
    input.touch([], at: 0.3)
    input.touch(.b, at: 0.4)
    #expect(input.keys(at: 0.4) == [.a, .b])
  }

  @Test func aWornStickDoesntSilenceTheScreen() {
    var input = InputMixer()
    input.pad(held(stick: [0.5, 0]), map: .nintendo)
    input.holdUntilReleased()
    input.touch(.a, at: 1)
    #expect(input.keys(at: 1) == .a)
  }

  @Test func aStickThatNeverComesBackDoesntSilenceTheButtons() {
    var input = InputMixer()
    input.pad(held(.r2, stick: [0.4, 0]), map: .nintendo)
    input.holdUntilReleased()
    input.pad(held(.r2, .east, stick: [0.4, 0]), map: .nintendo)
    #expect(input.keys(at: 0).isEmpty, "one more button isn't letting go")
    #expect(input.actions.isEmpty, "actions wait with the buttons")

    input.pad(held(stick: [0.4, 0]), map: .nintendo)
    input.pad(held(.r2, .east, stick: [0.4, 0]), map: .nintendo)
    #expect(input.isPressed(at: 0))
    #expect(input.keys(at: 0) == .a, "the stick still waits")
    #expect(input.actions == [.fast])

    input.pad(held(.east), map: .nintendo)
    input.pad(held(.east, stick: [0.4, 0]), map: .nintendo)
    #expect(input.keys(at: 0) == [.a, .right], "let go once, the stick counts again")
  }

  @Test func aHeldButtonDoesntSilenceAStickThatWasLetGo() {
    var input = InputMixer()
    input.pad(held(.east, stick: [1, 0]), map: .nintendo)
    input.holdUntilReleased()
    input.pad(held(.east), map: .nintendo)
    input.pad(held(.east, stick: [1, 0]), map: .nintendo)
    #expect(input.keys(at: 0) == .right)
  }

  @Test func slidingAcrossTheDpadNeverPressesBothWays() {
    var input = InputMixer()
    input.touch(.left, at: 1)
    input.touch(.right, at: 1.020)
    #expect(input.keys(at: 1.021) == .right)
    input.touch(.up, at: 1.040)
    #expect(input.keys(at: 1.041) == [.right, .up])
    input.touch(.down, at: 1.060)
    #expect(input.keys(at: 1.061) == [.right, .down])
  }

  @Test func aPauseEndsAQuickTapAtOnce() {
    var input = InputMixer()
    input.touch(.a, at: 1)
    input.touch([], at: 1.010)
    input.holdUntilReleased()
    #expect(input.keys(at: 1.020).isEmpty)
    input.touch(.b, at: 1.030)
    #expect(input.keys(at: 1.030) == .b, "nothing was held, so a new press counts")
  }

  @Test func aTapWhileWaitingIsNotPlayedLater() {
    var input = InputMixer()
    input.touch(.a, at: 0)
    input.holdUntilReleased()
    input.touch([.a, .b], at: 1)
    input.touch([], at: 1.010)
    #expect(input.keys(at: 1.020).isEmpty)
  }
}

@MainActor private final class PretendPads: PadSource {
  var report: @MainActor (PadEvent) -> Void = { _ in }
  func start(_ report: @escaping @MainActor (PadEvent) -> Void) { self.report = report }
}

@MainActor @Suite struct ControllerWatcherTests {
  private let pads = PretendPads()
  private let watcher: ControllerWatcher
  private let log = Log()

  @MainActor private final class Log {
    var states: [PadState?] = []
    var typed: [KeySet] = []
    var timesLeft = 0
  }

  init() {
    watcher = ControllerWatcher(source: pads)
    watcher.onState = { [log] in log.states.append($0) }
    watcher.onTyped = { [log] in log.typed.append($0) }
    watcher.onLeft = { [log] in log.timesLeft += 1 }
    watcher.start()
  }

  @Test func theNewestControllerIsTheOneInUse() {
    pads.report(.arrived(AttachedPad(id: 1, kind: "Xbox One")))
    pads.report(.changed(1, held(.south)))
    pads.report(.arrived(AttachedPad(id: 2, kind: "DualSense", marks: [.south: "xmark.circle"])))
    #expect(watcher.active?.kind == "DualSense")
    #expect(log.states.last == up, "the old one's button is let go")
    pads.report(.changed(1, held(.east)))
    #expect(log.states.last == up)
    pads.report(.changed(2, held(.north)))
    #expect(log.states.last == held(.north))
  }

  @Test func onlyTheOneInUseLeavingCounts() {
    pads.report(.arrived(AttachedPad(id: 1, kind: "Xbox One")))
    pads.report(.arrived(AttachedPad(id: 2, kind: "DualSense")))
    pads.report(.left(1))
    #expect(log.timesLeft == 0)
    #expect(watcher.active?.id == 2)
    pads.report(.changed(2, held(.east)))
    pads.report(.left(2))
    #expect(log.timesLeft == 1)
    #expect(watcher.active == nil)
    #expect(log.states.last == .some(nil), "nothing stays pressed")
    pads.report(.left(2))
    #expect(log.timesLeft == 1)
  }

  @Test func aControllerThatComesBackHoldsNothing() {
    let pad = AttachedPad(id: 1, kind: "Xbox One")
    pads.report(.arrived(pad))
    pads.report(.changed(1, held(.east)))
    pads.report(.left(1))
    pads.report(.arrived(pad))
    #expect(log.states.last == up)
  }

  @Test func theOneBeforeTakesOver() {
    pads.report(.arrived(AttachedPad(id: 1, kind: "Xbox One")))
    pads.report(.arrived(AttachedPad(id: 2, kind: "DualSense")))
    pads.report(.changed(1, held(.west)))
    pads.report(.left(2))
    #expect(watcher.active?.id == 1)
    #expect(log.states.last == held(.west))
  }

  @Test func typedKeysArrive() {
    pads.report(.typed([.a, .up]))
    #expect(log.typed == [[.a, .up]])
  }
}
