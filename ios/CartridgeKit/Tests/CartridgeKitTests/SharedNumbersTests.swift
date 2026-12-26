import CartridgeKit
import Foundation
import Testing

func shared<T: Decodable>(_ name: String, as type: T.Type = T.self) throws -> T {
  let file = repository.appending(path: "fixtures/shared/\(name).json")
  return try JSONDecoder().decode(type, from: Data(contentsOf: file))
}

/// Another processor may round the last digits differently.
private let roundingError = 1e-12

private struct SpringNumbers: Decodable {
  let frequency, damping: Double
  let rising, turning: [SIMD2<Double>]
}

private struct OddStep: Decodable {
  let spring: String
  let value, velocity, target, dt: Double
  let reduced, moving: Bool
  let after: SIMD2<Double>
}

@Suite struct SharedNumbersTests {
  @Test func springsMoveAsTheDesktopsDo() throws {
    let numbers: [String: SpringNumbers] = try shared("springs")
    #expect(Set(numbers.keys) == Set(Spring.allCases.map(\.rawValue)))
    for spring in Spring.allCases {
      let desktop = try #require(numbers[spring.rawValue])
      #expect(abs(spring.frequency - desktop.frequency) <= roundingError)
      #expect(abs(spring.damping - desktop.damping) <= roundingError)
      #expect(desktop.rising.count == 30)
      #expect(desktop.turning.count == 30)
      var rising = Axis(0, spring)
      var turning = Axis(0, spring)
      for step in 0..<30 {
        rising.target = 1
        turning.target = step < 10 ? 1 : 0
        _ = rising.step(1.0 / 60, reduced: false)
        _ = turning.step(1.0 / 60, reduced: false)
        for (axis, expected) in [(rising, desktop.rising[step]), (turning, desktop.turning[step])] {
          #expect(abs(axis.value - expected[0]) <= roundingError, "\(spring) step \(step)")
          #expect(abs(axis.velocity - expected[1]) <= roundingError, "\(spring) step \(step)")
        }
      }
    }
  }

  @Test func oddStepsMatchTheDesktopsToo() throws {
    let steps: [OddStep] = try shared("spring-steps")
    #expect(steps.count == 40)
    for step in steps {
      var axis = Axis(step.value, try #require(Spring(rawValue: step.spring)))
      axis.kick(step.velocity)
      axis.target = step.target
      let isMoving = axis.step(step.dt, reduced: step.reduced)
      #expect(isMoving == step.moving, "\(step)")
      #expect(abs(axis.value - step.after[0]) <= roundingError, "\(step)")
      #expect(abs(axis.velocity - step.after[1]) <= roundingError, "\(step)")
    }
  }

  @Test func allEightSchemesHaveTheDesktopsColours() throws {
    let desktop: [Scheme] = try shared("schemes")
    #expect(Scheme.all.map(\.id) == desktop.map(\.id))
    #expect(Scheme.all.count == 8)
    for (ours, theirs) in zip(Scheme.all, desktop) {
      #expect(ours.name == theirs.name)
      #expect(ours.ridges.count == 12)
      let colours = [ours.film, ours.body, ours.deep, ours.metal] + ours.ridges
      let expected = [theirs.film, theirs.body, theirs.deep, theirs.metal] + theirs.ridges
      for (colour, right) in zip(colours, expected) {
        for part in 0..<3 { #expect(abs(colour[part] - right[part]) < 1e-5, "\(ours.name)") }
      }
    }
  }

  @Test func keysHaveTheDesktopsBits() throws {
    let bits: [String: UInt16] = try shared("keys")
    let ours: [String: KeySet] = [
      "a": .a, "b": .b, "select": .select, "start": .start, "right": .right, "left": .left, "up": .up,
      "down": .down, "r": .r, "l": .l,
    ]
    #expect(ours.mapValues(\.rawValue) == bits)
  }
}

@Suite struct AxisTests {
  @Test func anAxisThatWasOnlyKickedIsMoving() {
    var axis = Axis(0, .press)
    #expect(!axis.isMoving)
    axis.kick(1)
    #expect(axis.isMoving)
  }

  @Test func anAxisAtRestStaysStill() {
    var axis = Axis(0.4, .land)
    let isMoving = axis.step(1.0 / 60, reduced: false)
    #expect(!isMoving)
    #expect(axis.value == 0.4)
  }

  @Test func aPictureDrawnTwiceAtOnceMovesNothing() {
    // Close enough to its target that any time at all would end it there.
    var axis = Axis(0.00005, .land)
    axis.target = 0
    let isMoving = axis.step(0, reduced: false)
    #expect(isMoving)
    #expect(axis.value == 0.00005)
  }

  @Test func aKickMovesAnAxisAndItComesBack() {
    var axis = Axis(0, .press)
    axis.kick(2)
    axis.kick(1)
    #expect(axis.velocity == 3)
    var steps = 0
    var furthest = 0.0
    while axis.step(1.0 / 60, reduced: false) && steps < 200 {
      furthest = max(furthest, axis.value)
      steps += 1
    }
    #expect(furthest > 0.02)
    #expect(steps < 60)
    #expect(axis.value == 0 && axis.velocity == 0)
  }
}
