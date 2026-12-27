import CartridgeKit
import Testing

@Suite struct SoundPlanTests {
  private var plan = SoundPlan()

  /// Playing, with sound.
  private mutating func play() {
    #expect(plan.play(true) == .start(withNewEngine: true))
    #expect(plan.started(true) == nil)
  }

  @Test mutating func soundComesBackAfterACallThatNeverSaysItIsOver() {
    play()
    #expect(plan.lost() == .waitASecond)
    for _ in 0..<3 {
      #expect(plan.secondPassed() == .start(withNewEngine: true))
      #expect(plan.started(false) == .waitASecond, "the call goes on")
    }
    #expect(plan.secondPassed() == .start(withNewEngine: true))
    #expect(plan.started(true) == nil)
  }

  @Test mutating func soundComesBackAtOnceWhenTheCallSaysItIsOver() {
    play()
    #expect(plan.lost() == .waitASecond)
    #expect(plan.engineBroke() == .start(withNewEngine: true))
    #expect(plan.started(true) == nil)
    #expect(plan.secondPassed() == nil, "sound that is back isn't started twice")
    #expect(plan.lost() == .waitASecond, "the next call is waited for too")
  }

  @Test mutating func anEngineThatStartedDuringTheCallIsReplacedWhenItEnds() {
    play()
    #expect(plan.lost() == .waitASecond)
    #expect(plan.secondPassed() == .start(withNewEngine: true))
    #expect(plan.started(true) == nil, "it may be running unheard")
    #expect(plan.engineBroke() == .start(withNewEngine: true))
  }

  @Test mutating func pausingTwiceDuringACallLeavesOneWait() {
    play()
    #expect(plan.lost() == .waitASecond)
    for _ in 0..<2 {
      #expect(plan.play(false) == .pause)
      #expect(plan.play(true) == .start(withNewEngine: true))
      #expect(plan.started(false) == nil, "one wait is on its way already")
    }
    #expect(plan.secondPassed() == .start(withNewEngine: true))
    #expect(plan.started(false) == .waitASecond)
  }

  @Test mutating func nothingStartsWhilePaused() {
    play()
    #expect(plan.lost() == .waitASecond)
    #expect(plan.play(false) == .pause)
    #expect(plan.secondPassed() == nil)
    #expect(plan.engineBroke() == nil)
    #expect(plan.lost() == nil)
    #expect(plan.play(true) == .start(withNewEngine: true))
  }

  @Test mutating func aResetWhilePausedGivesANewEngineOnPlayingOn() {
    play()
    #expect(plan.play(false) == .pause)
    #expect(plan.play(true) == .start(withNewEngine: false), "an ordinary pause keeps the engine")
    #expect(plan.started(true) == nil)
    #expect(plan.play(false) == .pause)
    #expect(plan.engineBroke() == nil)
    #expect(plan.play(true) == .start(withNewEngine: true))
  }

  @Test mutating func headphonesComingOrGoingStartANewEngineAtOnce() {
    play()
    #expect(plan.engineBroke() == .start(withNewEngine: true))
  }
}
