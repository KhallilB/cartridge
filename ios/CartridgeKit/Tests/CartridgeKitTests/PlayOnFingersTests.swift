import CartridgeKit
import Testing

@Suite struct PlayOnFingersTests {
  @Test func aFingerLiftedFromThePausedScreenPlaysOnOnce() {
    var fingers = PlayOnFingers()
    fingers.began([1, 2])
    let plays1 = fingers.ended([2])
    #expect(plays1)
    let plays2 = fingers.ended([2])
    #expect(!plays2)
    fingers.forget()
    let plays3 = fingers.ended([1])
    #expect(!plays3, "it has played on already")
  }

  @Test func aFingerRestedBeforeControlsOpenedDoesNotPlayOnAfterDone() {
    var fingers = PlayOnFingers()
    fingers.began([1])
    fingers.cover(true)
    fingers.cover(false)
    let plays4 = fingers.ended([1])
    #expect(!plays4)
  }

  @Test(arguments: [true, false]) func aFingerThatLandsUnderControlsNeverPlaysOn(liftsAfterDone: Bool) {
    var fingers = PlayOnFingers()
    fingers.cover(true)
    fingers.began([1])
    if liftsAfterDone { fingers.cover(false) }
    let plays5 = fingers.ended([1])
    #expect(!plays5)
  }

  /// The screen says what covers it at every change, not only when that changes.
  @Test func aFingerAfterDonePlaysOn() {
    var fingers = PlayOnFingers()
    fingers.cover(true)
    fingers.cover(false)
    fingers.began([1])
    fingers.cover(false)
    let plays6 = fingers.ended([1])
    #expect(plays6)
  }
}
