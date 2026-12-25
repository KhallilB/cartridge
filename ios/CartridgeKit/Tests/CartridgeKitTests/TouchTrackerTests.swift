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

    let split = (a.x + b.x) / 2
    touches.moved(1, to: CGPoint(x: split + 9, y: a.y))
    #expect(touches.keys == [.a, .b])
    touches.moved(1, to: CGPoint(x: split + 9.6, y: a.y))
    #expect(touches.keys == .a)
  }

  @Test func aThumbOnANeverSlidesOntoAnotherKey() throws {
    var touches = TouchTracker(layout: layout)
    touches.began(1, at: try centre(.a))
    // Straying, it keeps the nearer of the two.
    for (key, held) in [(KeySet.start, KeySet.b), (.select, .b), (.l, .b), (.r, .a)] {
      touches.moved(1, to: try centre(key))
      #expect(touches.keys == held)
    }
    touches.began(2, at: try centre(.start))
    touches.moved(2, to: try centre(.a))
    #expect(touches.keys.contains(.start))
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
