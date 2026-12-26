import CartridgeKit
import Foundation
import Testing

/// Keys pressed and held through VoiceOver, without a finger on the glass.
@MainActor @Suite struct VoiceKeysTests {
  private let folder = Folder()

  private func playing() throws -> GameSession {
    let session = try GameSession(game: Data(homebrew), files: folder.files)
    session.resume()
    return session
  }

  private func held(_ input: InputMixer, at time: Double = 9) -> KeySet {
    var input = input
    return input.keys(at: time)
  }

  @Test func aDoubleTapPressesOnceAndLongEnoughForTheGameToSee() {
    var input = InputMixer()
    input.tap(.a, at: 1)
    #expect(input.isPressed(at: 1), "so it plays on from a pause as well")
    #expect(held(input, at: 1.079) == .a)
    #expect(held(input, at: 1.081) == [])
  }

  @Test func aHeldKeyStaysDownUntilItIsLetGoByNameOrByADoubleTap() {
    var input = InputMixer()
    input.keep(.b, true)
    #expect(held(input, at: 1_000) == .b)
    input.keep(.b, false)
    #expect(held(input) == [])
    input.keep(.b, true)
    input.tap(.b, at: 1)
    #expect(held(input, at: 1) == [])
  }

  @Test(arguments: [(KeySet.left, KeySet.right), (.right, .left), (.up, .down), (.down, .up)])
  func oneWayHeldLetsGoOfTheOther(first: KeySet, second: KeySet) {
    var input = InputMixer()
    input.keep([.a, first], true)
    input.keep(second, true)
    #expect(held(input) == [.a, second])
  }

  @Test func aThumbGoesTheOtherWayAndAHeldKeyWaitsForIt() {
    var input = InputMixer()
    input.keep([.left, .b], true)
    input.touch([.right, .up], at: 1)
    #expect(held(input) == [.right, .up, .b])
    input.touch([], at: 2)
    #expect(held(input) == [.left, .b])
    input.tap(.right, at: 3)
    #expect(held(input, at: 3) == [.right, .b])
  }

  @Test func pausingLeavingAndGoingOnLetGo() throws {
    let session = try playing()
    let stops: [(String, () -> Void)] = [
      ("a pause", { session.pause(.person) }), ("leaving", { session.leaveForeground() }),
      ("the cartridge coming out", { session.pause(.out) }),
    ]
    for (name, stop) in stops {
      session.input.keep(.right, true)
      #expect(held(session.input) == .right)
      stop()
      #expect(held(session.input) == [], "\(name)")
      session.putBack()
      session.resume()
      #expect(held(session.input) == [], "after \(name)")
      session.input.touch(.a, at: 1)
      #expect(held(session.input) == .a, "the next finger presses at once")
      session.input.touch([], at: 2)
    }
  }

  /// What the Controls screen, the question and starting again all call.
  @Test func anythingThatOpensOverTheGameLetsGo() {
    var input = InputMixer()
    input.keep([.right, .a], true)
    input.holdUntilReleased()
    #expect(held(input) == [])
  }

  @Test func aControllerComingOrGoingLetsGo() {
    var input = InputMixer()
    input.pad(nil, map: .nintendo)
    input.keep(.right, true)
    input.pad(nil, map: .nintendo)
    #expect(held(input) == .right, "nothing came")
    input.pad(PadState(), map: .nintendo)
    #expect(held(input) == [])
    input.keep(.right, true)
    input.pad(PadState(pressed: [.south]), map: .nintendo)
    #expect(held(input) == [.right, .b])
    input.pad(nil, map: .nintendo)
    #expect(held(input) == [])
  }

  /// Every game is resumed before it is played, and that looks at the controller again.
  @Test func aControllerComingToAGameThatWasResumedLetsGo() throws {
    let session = try playing()
    session.input.keep(.right, true)
    session.input.pad(PadState(), map: .nintendo)
    #expect(held(session.input) == [])
    session.input.keep(.right, true)
    session.input.holdUntilReleased()
    session.input.keep(.right, true)
    session.input.pad(PadState(), map: .nintendo)
    #expect(held(session.input) == .right, "the same controller")
    session.input.pad(nil, map: .nintendo)
    #expect(held(session.input) == [])
  }

  @Test func aFingerTakesAHeldKeyOverSoLiftingItLetsGo() {
    var input = InputMixer()
    input.keep([.right, .b], true)
    input.touch(.right, at: 1)
    #expect(held(input) == [.right, .b])
    input.touch([], at: 2)
    #expect(held(input) == .b, "the key nobody touched stays")
    input.keep(.right, true)
    input.touch(.up, at: 3)
    input.touch([.up, .right], at: 4)
    input.touch(.up, at: 5)
    #expect(held(input) == [.up, .b], "also a thumb that slides over it")
  }

  /// What the app does once VoiceOver is off.
  @Test func everyHeldKeyCanBeLetGoAtOnce() {
    var input = InputMixer()
    input.keep([.right, .up, .a, .l], true)
    input.touch(.b, at: 1)
    input.keep(KeySet(rawValue: .max), false)
    #expect(held(input) == .b)
  }
}
