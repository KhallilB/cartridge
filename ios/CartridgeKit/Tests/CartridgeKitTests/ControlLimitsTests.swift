import CartridgeKit
import Foundation
import Testing

/// What the size and height controls can do on each screen.
@Suite struct ControlLimitsTests {
  private func steps(_ range: ClosedRange<Double>) -> [Double] {
    (0...10).map { range.lowerBound + (range.upperBound - range.lowerBound) * Double($0) / 10 }
  }

  @Test(arguments: Screen.all) func everyPartOfTheSizeControlChangesTheKeys(screen: Screen) {
    guard let sizes = screen.layout().sizes else {
      // A small iPhone that shows everything larger, held each way.
      #expect([CGSize(width: 320, height: 568), CGSize(width: 693, height: 320)].contains(screen.size))
      return #expect(screen.layout(scale: 0).dpad == screen.layout(scale: 9).dpad)
    }
    let radii = steps(sizes).map { screen.layout(scale: $0).dpad.radius }
    let step = (radii[10] - radii[0]) / 10
    #expect(step > 0.1, "\(radii)")
    #expect(zip(radii, radii.dropFirst()).allSatisfy { abs($1 - $0 - step) < 0.01 }, "\(radii)")
    #expect(abs(screen.layout(scale: 0).dpad.radius - radii[0]) < 0.001, "nothing is smaller")
    #expect(abs(screen.layout(scale: 9).dpad.radius - radii[10]) < 0.001, "nor larger")
  }

  /// Each direction is a third of the D-pad.
  @Test(arguments: Screen.every) func aDirectionNeverGetsTooSmallForAThumb(screen: Screen) {
    let (approved, smallest) = (screen.layout().dpad.radius, screen.layout(scale: 0).dpad.radius)
    #expect(smallest * 2 / 3 >= min(44, approved * 2 / 3) - 0.001, "\(smallest)")
  }

  @Test(arguments: [(Screen.approved, 0.85...1.1698), (.upright[5], 0.85...1.1698), (.upright[1], 0.85...0.957)])
  func uprightTheKeysShrinkTo85Percent(screen: Screen, sizes: ClosedRange<Double>) throws {
    let found = try #require(screen.layout().sizes)
    #expect(abs(found.lowerBound - sizes.lowerBound) < 0.001 && abs(found.upperBound - sizes.upperBound) < 0.001, "\(found)")
  }

  @Test(arguments: Screen.every, [0.85, 1, 1.2]) func everyPartOfTheHeightControlMovesTheKeys(screen: Screen, scale: Double) {
    let layout = screen.layout(scale: scale)
    let places = { (lift: Double) in screen.layout(scale: scale, lift: lift).dpad.centre.y }
    guard let heights = layout.heights else {
      return #expect(abs(places(0) - places(1)) < 1, "there is no room to move them")
    }
    let ys = steps(heights).map(places)
    let step = (ys[0] - ys[10]) / 10
    #expect(step >= 0.1, "\(ys)")
    #expect(zip(ys, ys.dropFirst()).allSatisfy { abs($0 - $1 - step) < 0.01 }, "\(ys)")
    #expect(abs(places(0) - ys[0]) < 0.001 && abs(places(1) - ys[10]) < 0.001, "nothing beyond its ends")
    #expect(heights.contains(0.5))
  }

  @Test(arguments: Screen.sideways) func sidewaysTheHeightStartsAtItsLowest(screen: Screen) {
    #expect(screen.layout().heights.map { $0.lowerBound == 0.5 } ?? (screen.size.width == 693))
  }

  /// The camera may stop the keys from growing. It never makes them smaller than approved.
  @Test(arguments: Screen.sideways) func sidewaysSizeOneIsTheApprovedSize(screen: Screen) {
    let layout = screen.layout()
    let unit = screen.size.height / 393
    #expect(abs(layout.dpad.radius - 66.5 * unit) < 0.001, "\(layout.dpad.radius)")
    #expect(abs(layout.dpad.centre.y - (screen.size.height - 76.5 * unit)) < 0.001, "\(layout.dpad.centre)")
    #expect(layout.sizes?.contains(1) ?? true)
  }

  @Test func theShortestIPhoneHasNoRoomForAHeight() {
    #expect(Screen.upright[1].layout().heights == nil)
    #expect(Screen.approved.layout().heights != nil && Screen.upright[5].layout().heights != nil)
  }

  /// The black area of `simctl io screenshot --mask=black` on an iPhone 16, 17 Pro, 17 Pro Max, 16 Plus and Air:
  /// how long it is and how far from the edge, in points. All are 36.7 wide. The iPhone 18 Pro's is only 94 long.
  @Test(arguments: [
    (Screen.approvedSideways, long: 125.0, away: 11.3), (.sideways[4], 124.7, 14), (.sideways[5], 124.7, 14),
    (Screen(932, 430, Insets(leading: 59, bottom: 21, trailing: 59)), 125.4, 11.3),
    (Screen(912, 420, Insets(leading: 68, bottom: 21, trailing: 68)), 121.4, 20),
  ])
  func noKeyIsUnderTheCameraWhicheverWayThePhoneIsHeld(screen: Screen, long: Double, away: Double) {
    let (round, half) = (CGFloat(36.7 / 2), CGFloat(long / 2))
    let middle = screen.size.height / 2
    for (scale, lift) in stride(from: 0.85, through: 1.2, by: 0.05).flatMap({ scale in
      stride(from: 0, through: 1, by: 0.1).map { (scale, $0) }
    }) {
      let layout = screen.layout(scale: scale, lift: lift)
      for key in layout.scene.keys {
        let corners = [SIMD2<Float>(-1, -1), [1, -1], [-1, 1], [1, 1]].map { corner in
          let flat = corner * key.half, (sine, cosine) = (sin(key.angle), cos(key.angle))
          let turned = SIMD2(flat.x * cosine - flat.y * sine, flat.x * sine + flat.y * cosine)
          return layout.scene.onScreen(key.centre + turned, in: layout.sceneFrame)
        }
        let (left, right) = (corners.map(\.x).min()!, corners.map(\.x).max()!)
        let (top, bottom) = (corners.map(\.y).min()!, corners.map(\.y).max()!)
        // The keys' corners are round too.
        let corner = CGFloat(key.corner) * layout.sceneFrame.width / CGFloat(2 * layout.scene.halfWidth)
        let down = max(top + corner - (middle + half - round), middle - half + round - bottom + corner, 0)
        for island in [away + round, screen.size.width - away - round] {
          let across = max(left + corner - island, island - right + corner, 0)
          #expect(hypot(across, down) >= round + corner, "\(key.key) at size \(scale), height \(lift)")
        }
      }
    }
  }
}
