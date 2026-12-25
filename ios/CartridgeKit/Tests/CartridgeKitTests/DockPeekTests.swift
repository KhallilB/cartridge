@testable import CartridgeKit
import CoreGraphics
import Metal
import Testing

/// Beside a real controller, the dock and the round key come up for a finger and go again.
@Suite struct DockPeekTests {
  // MARK: For how long

  @Test func theFirstTouchOnlyBringsThemUpForThreeSeconds() {
    var peek = DockPeek()
    #expect(!peek.isShown(at: 10) && peek.hidesAt == nil)
    let first = peek.touch(at: 10)
    #expect(!first, "there was nothing to touch yet")
    #expect(peek.isShown(at: 12.9) && !peek.isShown(at: 13) && peek.hidesAt == 13)
    let second = peek.touch(at: 12)
    #expect(second && peek.isShown(at: 14.9) && !peek.isShown(at: 15))
    let late = peek.touch(at: 20)
    #expect(!late)
  }

  @Test func aFingerOnThemKeepsThemThere() {
    var peek = DockPeek()
    _ = peek.touch(at: 0)
    _ = peek.touch(at: 1)
    peek.hold(true, at: 1)
    #expect(peek.isShown(at: 100) && peek.hidesAt == nil)
    peek.hold(false, at: 100)
    #expect(peek.isShown(at: 102.9) && !peek.isShown(at: 103))
    peek.hold(false, at: 110)
    #expect(!peek.isShown(at: 110), "letting go of nothing brings nothing up")
  }

  // MARK: How they move

  private func play(_ motion: inout ControllerMotion, _ seconds: Double) -> [ControllerPose] {
    (0..<Int(seconds * 120)).map { _ in
      _ = motion.advance(1.0 / 120, reduced: false)
      return motion.pose
    }
  }

  @Test func theyComeUpWhenAskedForAndGoAgain() throws {
    var motion = ControllerMotion(scene: Screen.tall.layout().scene)
    motion.showDock(true)
    #expect(play(&motion, 1).allSatisfy { $0.roundKeyUp == 0 && $0.dockShown == 1 }, "without a controller they are there")
    motion.showDock(false)
    motion.setAttached(true)
    #expect(try #require(play(&motion, 2).last).dockShown == 0)
    motion.showDock(true)
    let up = play(&motion, 1)
    #expect(up.last?.dockShown == 1 && up.last?.roundKeyUp == 1 && up.allSatisfy { $0.lift < -0.31 })
    #expect(up[0].dockShown < 0.2 && up[0].roundKeyUp < 0.2)
    motion.showDock(false)
    let down = play(&motion, 2)
    #expect(down.last?.dockShown == 0 && down.last?.roundKeyUp == 0)
  }

  @Test func whenTheControllerLeavesTheKeysWaitUntilTheDockIsGone() throws {
    var motion = ControllerMotion(scene: Screen.tall.layout().scene)
    motion.setAttached(true)
    motion.showDock(true)
    _ = play(&motion, 3)
    motion.setAttached(false)
    var last: Float = 1
    var hasMoved = false
    for _ in 0..<360 {
      let pose = play(&motion, 1.0 / 120)[0]
      if motion.areKeysDown {
        #expect(!hasMoved && pose.lift <= -0.31 && pose.dockShown <= last)
        last = pose.dockShown
      } else if !hasMoved {
        hasMoved = true
        #expect(last <= 0.1 && pose.dockShown < 0.1 && pose.roundKeyUp == 0)
      }
    }
    #expect(motion.pose.lift == 0 && motion.pose.dockShown == 1)
  }

  @Test func withLessMotionTheyAreThereAtOnce() {
    var motion = ControllerMotion(scene: Screen.tall.layout().scene)
    func step(_ change: (inout ControllerMotion) -> Void) -> ControllerPose {
      change(&motion)
      _ = motion.advance(1.0 / 120, reduced: true)
      return motion.pose
    }
    _ = step { $0.setAttached(true) }
    let up = step { $0.showDock(true) }
    #expect(up.dockShown == 1 && up.roundKeyUp == 1)
    let back = step { $0.setAttached(false) }
    #expect(back.dockShown == 1 && back.roundKeyUp == 0 && back.lift == 0 && !motion.areKeysDown)
  }

  // MARK: How they look

  @Test(.enabled(if: canDraw, "this machine has no graphics"), arguments: [Screen.tall, .tallSideways])
  fileprivate func theRoundKeyStandsByItselfWhereAFingerFindsIt(screen: Screen) throws {
    let layout = screen.layout()
    var stage = ControllerFrames.Stage(
      layout: layout, size: screen.size, ratio: 1, scheme: Scheme.all[1], isAttached: true, isCalm: false)
    let easel = try Easel(size: screen.size, ratio: 1)
    func drawing(shown: Bool, held: Bool = false) throws -> Drawing {
      stage.isDockShown = shown
      var frames = ControllerFrames(stage)
      frames.hold(InputMixer(), roundKey: held, at: 0)
      var last: ControllerRenderer.Picture?
      for count in 0..<200 { last = frames.next(at: Double(count) / 60)?.picture ?? last }
      return try easel.rest(#require(last))
    }
    /// How much bluer than red the picture is there, on average.
    func blue(_ drawing: Drawing, _ place: CGRect) -> Int {
      var sum = 0
      for y in Int(place.minY)..<Int(place.maxY) {
        for x in Int(place.minX)..<Int(place.maxX) {
          let pixel = (y * drawing.width + x) * 4
          sum += Int(drawing.bytes[pixel + 2]) - Int(drawing.bytes[pixel])
        }
      }
      return sum / (Int(place.maxX) - Int(place.minX)) / (Int(place.maxY) - Int(place.minY))
    }
    let key = CGRect(centre: layout.attachedRoundKey.centre, size: CGSize(width: 24, height: 22))
    let (away, up, held) = try (drawing(shown: false), drawing(shown: true), drawing(shown: true, held: true))
    #expect(blue(away, key) < 30 && blue(up, key) > 60, "\(blue(away, key)) \(blue(up, key))")
    #expect(blue(held, key) != blue(up, key), "it lights under a finger")
    let dock = layout.attachedDockFrame
    let shoulder = CGRect(x: dock.midX - 10, y: dock.minY + 104 * dock.width / 260, width: 20, height: 4)
    #expect(blue(away, shoulder) < 30 && blue(up, shoulder) > 60, "\(blue(away, shoulder)) \(blue(up, shoulder))")
  }
}
