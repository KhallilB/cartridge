import CartridgeKit
import Testing

/// What VoiceOver says as the game stops, controllers come and go, and messages appear.
@Suite struct SayingsTests {
  /// What is said after each change, one after another.
  private func said(from start: Sayings = Sayings(), _ changes: ((inout Sayings) -> Void)...) -> [String?] {
    var now = start
    return changes.map { change in
      let before = now
      change(&now)
      return now.news(since: before)
    }
  }

  @Test func aPauseIsSaidOnce() {
    #expect(
      said({ $0.pause = .person }, { _ in }, { $0.pause = nil }, { $0.pause = .tray }) == ["Paused.", nil, nil, "Paused."])
  }

  @Test func theAppStartingAndComingBackSayNothing() {
    #expect(said({ $0.pause = .leftApp }, { $0.pause = nil }, { $0.pause = .leftApp }) == [nil, nil, nil])
  }

  @Test func theCartridgeComingOutSaysHowToGoOnAndGoingInIsNoSecondPause() {
    let out = "Paused. Press the cartridge in."
    #expect(said({ $0.pause = .out }, { $0.pause = .person }) == [out, nil])
    #expect(said({ $0.pause = .person }, { $0.pause = .out }) == ["Paused.", out])
  }

  @Test func aControllerIsSaidOnceAsItComesAndOnceAsItGoes() {
    let pulled = { (now: inout Sayings) in (now.isAttached, now.pause) = (false, .controllerLeft) }
    #expect(
      said({ $0.isAttached = true }, pulled) == ["Controller connected.", "Paused. Your controller disconnected."])
    #expect(
      said({ $0.pause = .person }, { $0.isAttached = true }, { $0.isAttached = false })
        == ["Paused.", "Controller connected.", "Your controller disconnected."], "paused already")
    #expect(
      said({ $0.isAttached = true }, pulled, { $0.isAttached = true }, { $0.isAttached = false }).last
        == "Your controller disconnected.", "and again before playing on")
  }

  /// The game is away meanwhile, and this is the first look after it.
  @Test func aControllerThatLeftWhileAwayIsSaidOnce() {
    var away = Sayings()
    (away.isAttached, away.pause) = (true, .leftApp)
    #expect(
      said(from: away, { ($0.isAttached, $0.pause) = (false, .controllerLeft) })
        == ["Paused. Your controller disconnected."])
  }

  /// A more serious one takes the screen for a while.
  @Test func aMessageThatComesBackIntoViewIsNotSaidAgain() {
    #expect(
      said(
        { $0.messages = ["Damaged."] }, { ($0.messages, $0.hidden) = (["Not saved."], ["Damaged."]) },
        { ($0.messages, $0.hidden) = (["Damaged."], []) }) == ["Damaged.", "Not saved.", nil])
    #expect(
      said({ ($0.messages, $0.hidden) = (["One."], ["Two."]) }, { ($0.messages, $0.hidden) = (["Two."], []) })
        == ["One.", "Two."], "nobody has heard this one yet")
    #expect(
      said(
        { $0.messages = ["1 left."] }, { ($0.messages, $0.hidden) = (["Not saved."], ["0 left."]) },
        { ($0.messages, $0.hidden) = (["0 left."], []) }).last == "0 left.", "its words changed")
    #expect(
      said(
        { $0.messages = ["One."] }, { ($0.messages, $0.hidden) = ([], ["One."]) }, { ($0.messages, $0.hidden) = ([], []) },
        { $0.messages = ["One."] }).last == "One.", "it was gone, so this is a new one")
  }

  @Test func eachMessageIsSaidOnceAsItAppearsAndTogetherWithTheRest() {
    #expect(
      said({ $0.messages = ["One."] }, { $0.messages = ["One.", "Two."] }, { $0.messages = ["Two."] }, { $0.messages = [] })
        == ["One.", "Two.", nil, nil])
    #expect(said({ ($0.pause, $0.messages) = (.person, ["One.", "Two."]) }) == ["Paused. One. Two."])
    #expect(said({ $0.messages = ["One."] }, { $0.messages = [] }, { $0.messages = ["One."] }) == ["One.", nil, "One."])
    #expect(said({ $0.messages = [] }, { $0.hidden = ["Hidden."] }) == [nil, nil])
  }
}
