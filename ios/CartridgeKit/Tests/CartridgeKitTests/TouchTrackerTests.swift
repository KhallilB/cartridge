import CartridgeKit
import Foundation
import Testing

@Suite struct InputTouchTests {
  let layout = Screen.approved.layout()

  private func centre(_ key: KeySet) throws -> CGPoint {
    let area = try #require(layout.keys.first { $0.key == key }).touch
    return CGPoint(x: area.midX, y: area.midY)
  }

  private func onDpad(degrees: Double, out: CGFloat = 50) -> CGPoint {
    let turn = degrees * .pi / 180
    return CGPoint(x: layout.dpad.centre.x + out * cos(turn), y: layout.dpad.centre.y - out * sin(turn))
  }

  @Test func dpadDirectionsByAngle() {
    let directions: [KeySet] = [
      .right, [.right, .up], .up, [.up, .left], .left, [.left, .down], .down, [.down, .right],
    ]
    var touches = TouchTracker(layout: layout)
    touches.began(1, at: onDpad(degrees: 0))
    for (index, direction) in directions.enumerated() {
      for off in [-22.0, 0, 22] {
        touches.moved(1, to: onDpad(degrees: Double(index) * 45 + off))
        #expect(touches.keys == direction, "\(index * 45)° \(off)")
      }
    }
    touches.moved(1, to: onDpad(degrees: 45, out: 8.9))
    #expect(touches.keys == [])
    touches.moved(1, to: onDpad(degrees: 45, out: 9.1))
    #expect(touches.keys == [.right, .up])
  }

  @Test func theDpadAnswersInItsCorners() {
    var touches = TouchTracker(layout: layout)
    let (centre, out) = (layout.dpad.centre, layout.dpad.radius - 2)
    touches.began(1, at: CGPoint(x: centre.x + out, y: centre.y - out))
    #expect(touches.keys == [.right, .up])
  }

  @Test func dpadFollowsAThumbThatLeavesIt() throws {
    var touches = TouchTracker(layout: layout)
    touches.began(1, at: onDpad(degrees: 180))
    touches.moved(1, to: try centre(.a))
    #expect(touches.keys == .right)
    touches.ended(1)
    #expect(touches.keys == [])
  }

  @Test func slidingFromAToBPressesBothOnTheWay() throws {
    let (a, b) = (try centre(.a), try centre(.b))
    var touches = TouchTracker(layout: layout)
    touches.began(1, at: a)
    var seen = [touches.keys]
    for step in 1...50 {
      let part = CGFloat(step) / 50
      touches.moved(1, to: CGPoint(x: a.x + (b.x - a.x) * part, y: a.y + (b.y - a.y) * part))
      if touches.keys != seen.last { seen.append(touches.keys) }
    }
    #expect(seen == [.a, [.a, .b], .b])

    // A thumb's width to the side of the line changes nothing.
    let (far, middle) = (hypot(a.x - b.x, a.y - b.y), CGPoint(x: (a.x + b.x) / 2, y: (a.y + b.y) / 2))
    let line = CGPoint(x: (a.x - b.x) / far, y: (a.y - b.y) / far)
    for (along, held) in [(8.9, [.a, .b]), (9.1, .a), (-8.9, [.a, .b]), (-9.1, .b)] as [(CGFloat, KeySet)] {
      for side in [-25, 0, 25] as [CGFloat] {
        touches.moved(
          1, to: CGPoint(x: middle.x + along * line.x - side * line.y, y: middle.y + along * line.y + side * line.x))
        #expect(touches.keys == held, "\(along) along, \(side) to the side")
      }
    }
  }

  @Test func aKeyStaysDownWhenOneOfTwoFingersOnItStrays() throws {
    let l = try centre(.l)
    var touches = TouchTracker(layout: layout)
    touches.began(1, at: l)
    touches.began(2, at: l)
    touches.moved(1, to: try centre(.r))
    #expect(touches.keys == .l)
    touches.moved(2, to: try centre(.r))
    #expect(touches.keys == [])
  }

  @Test func aFingerThatLeavesItsKeyLetsGoUntilItComesBack() throws {
    for area in layout.keys {
      let (middle, touch) = (try centre(area.key), area.touch)
      var touches = TouchTracker(layout: layout)
      touches.began(1, at: middle)
      touches.moved(1, to: CGPoint(x: touch.midX, y: touch.minY - 11.9))
      #expect(touches.keys == area.key, "12 points of room")
      touches.moved(1, to: CGPoint(x: touch.midX, y: touch.minY - 12.1))
      #expect(touches.keys == [])
      touches.moved(1, to: middle)
      #expect(touches.keys == area.key)
    }
  }

  @Test func aThumbNeverSlidesOntoAnotherKey() throws {
    let pairs: [(KeySet, [KeySet])] = [
      (.a, [.start, .select, .l, .r]), (.b, [.start, .select, .l, .r]), (.start, [.a, .b, .select]), (.r, [.a, .l]),
    ]
    for (key, others) in pairs {
      var touches = TouchTracker(layout: layout)
      touches.began(1, at: try centre(key))
      for other in others {
        touches.moved(1, to: try centre(other))
        #expect(touches.keys == [], "\(key) to \(other)")
      }
    }
  }

  @Test func keyHeldByTwoFingersStaysDownUntilBothLift() throws {
    var touches = TouchTracker(layout: layout)
    let l = try centre(.l)
    touches.began(1, at: l)
    touches.began(2, at: CGPoint(x: l.x + 5, y: l.y))
    touches.ended(1)
    #expect(touches.keys == .l)
    touches.ended(2)
    #expect(touches.keys == [])
  }

  @Test func twoThumbsHoldDifferentKeysAtOnce() throws {
    var touches = TouchTracker(layout: layout)
    touches.began(1, at: onDpad(degrees: 0))
    touches.began(2, at: try centre(.a))
    touches.moved(2, to: try centre(.b))
    #expect(touches.keys == [.right, .b])
  }

  @Test func aFingerThatLandsOnNothingPressesNothing() throws {
    var touches = TouchTracker(layout: layout)
    touches.began(1, at: CGPoint(x: layout.gameFrame.midX, y: layout.gameFrame.midY))
    touches.moved(1, to: try centre(.a))
    #expect(touches.keys == [])
  }

  /// The lift can go missing, and the system then hands the same id to a new finger.
  @Test func aFingerThatLandsAgainForgetsItsOldKey() throws {
    var touches = TouchTracker(layout: layout)
    touches.began(1, at: try centre(.a))
    touches.began(1, at: try centre(.l))
    #expect(touches.keys == .l)
    touches.began(1, at: CGPoint(x: layout.gameFrame.midX, y: layout.gameFrame.midY))
    #expect(touches.keys == [])
    touches.moved(1, to: try centre(.l))
    #expect(touches.keys == [])
  }

  @Test func releaseAllForgetsFingersStillDown() throws {
    var touches = TouchTracker(layout: layout)
    touches.began(1, at: onDpad(degrees: 0))
    touches.began(2, at: try centre(.a))
    touches.releaseAll()
    #expect(touches.keys == [])
    touches.moved(1, to: onDpad(degrees: 90))
    touches.moved(2, to: try centre(.b))
    #expect(touches.keys == [])
    touches.began(1, at: try centre(.b))
    #expect(touches.keys == .b)
  }
}
