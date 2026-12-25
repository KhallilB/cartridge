import CartridgeKit
import Foundation
import Testing

/// The renderer's sizes are in scene units, so a unit must be as large as the approved mock-up's.
@Suite struct InputSizeTests {
  private struct Places {
    let layout: ControllerLayout
    let points: CGFloat

    init(_ screen: Screen) {
      layout = screen.layout()
      points = layout.sceneFrame.width / CGFloat(2 * layout.scene.halfWidth)
    }

    func shown(_ x: Float, _ y: Float, height: Float = ControllerScene.keyTop) -> CGPoint {
      layout.scene.onScreen([x, y], height: height, in: layout.sceneFrame)
    }
  }

  @Test(arguments: Screen.all)
  func aUnitIsAsLargeAsTheMockUps(screen: Screen) {
    let size = min(screen.size.width, screen.size.height) / 393
    #expect(abs(Places(screen).points - 131 * min(max(size, 0.9), 1.1)) < 0.001)
  }

  /// Before, a unit was 150 points. This is that scene's arithmetic, so a key that moves on the glass fails.
  @Test(arguments: Screen.all)
  func theKeysStayWhereTheyWereOnTheGlass(screen: Screen) {
    let places = Places(screen)
    let (layout, frame) = (places.layout, places.layout.sceneFrame)
    let old = 150 * min(screen.size.width, screen.size.height) / 393
    let (sine, cosine) = (sin(CGFloat(ControllerScene.tilt)), cos(CGFloat(ControllerScene.tilt)))
    for key in layout.scene.keys {
      let middle = places.shown(key.centre.x, key.centre.y)
      let up = (frame.midY - middle.y) / old
      let y = (up * (20 - 0.26 * cosine) - 20 * 0.26 * sine) / (20 * cosine - up * sine)
      let x = (middle.x - frame.midX) / old * (20 + y * sine - 0.26 * cosine) / 20
      let half = CGSize(width: CGFloat(key.half.x) * places.points / old, height: CGFloat(key.half.y) * places.points / old)
      for side in [(-1, -1), (1, -1), (-1, 1), (1, 1)] as [(CGFloat, CGFloat)] {
        let (oldX, oldY) = (x + side.0 * half.width, y + side.1 * half.height)
        let near = 20 / (20 + oldY * sine - 0.26 * cosine) * old
        let was = CGPoint(x: frame.midX + oldX * near, y: frame.midY - (oldY * cosine + 0.26 * sine) * near)
        let now = places.shown(key.centre.x + Float(side.0) * key.half.x, key.centre.y + Float(side.1) * key.half.y)
        #expect(abs(now.x - was.x) < 0.5 && abs(now.y - was.y) < 0.5, "\(key.key) \(now) \(was)")
      }
    }
    for area in layout.keys {
      let key = layout.scene.keys.first { $0.key == area.key }!
      let middle = places.shown(key.centre.x, key.centre.y)
      #expect(abs(middle.x - area.touch.midX) < 0.01 && abs(middle.y - area.touch.midY) < 0.01, "\(area.key)")
    }
  }

  /// Only the scene says where these five are drawn. The numbers are the approved places, in points.
  @Test(arguments: [
    (Screen.approved, [[149, 658.6], [43, 658.6], [96, 609.8], [96, 707.4], [196.5, 550.6]]),
    (.approvedSideways, [[114.1, 316.5], [28.9, 316.5], [71.5, 277.3], [71.5, 355.7], [784, 116.7]]),
  ] as [(Screen, [[Double]])])
  func theArrowsAndTheRoundKeyAreWhereTheyWereApproved(screen: Screen, middles: [[Double]]) {
    let places = Places(screen)
    for (key, middle) in zip([4, 5, 6, 7, 10].map { places.layout.scene.keys[$0] }, middles) {
      let now = places.shown(key.centre.x, key.centre.y)
      #expect(abs(now.x - middle[0]) < 0.5 && abs(now.y - middle[1]) < 0.5, "\(key.key) \(now)")
    }
  }

  /// The mock-up leaves five points under the top's lower edge, where the body's front shows.
  @Test(arguments: Screen.all)
  func theBodyIsDrawnInItsPlace(screen: Screen) {
    let places = Places(screen)
    let (scene, body) = (places.layout.scene, places.layout.body)
    let size = min(screen.size.width, screen.size.height) / 393
    #expect(abs(body.minX - 6 * size) < 0.01 && abs(body.maxX - screen.size.width + 6 * size) < 0.01)
    #expect(abs(screen.size.height - body.maxY - (places.layout.isSideways ? 6 : 8) * size) < 0.01)
    func edge(_ x: Float, _ y: Float) -> CGPoint {
      places.shown(
        scene.bodyCentre.x + x * scene.bodyHalf.x, y == 0 ? 0 : scene.bodyCentre.y + y * scene.bodyHalf.y,
        height: ControllerScene.bodyTop)
    }
    #expect(abs(edge(0, 1).y - body.minY) < 0.5)
    #expect(abs(edge(0, -1).y - body.maxY + 5 * size) < 0.5)
    #expect(abs(edge(-1, 0).x - body.minX) < 0.5 && abs(edge(1, 0).x - body.maxX) < 0.5)
  }

  /// The mock-up's own numbers. Its camera looks at the body's middle and this one at the picture's, hence the slack.
  @Test(arguments: [
    (Screen.approved, SIMD2<Float>(1.4401, 1.4742)), (.approvedSideways, SIMD2(3.1751, 1.5458)),
  ])
  func theBodyIsTheMockUps(screen: Screen, half: SIMD2<Float>) {
    let scene = screen.layout().scene
    #expect(abs(scene.bodyHalf.x - half.x) < 0.01 && abs(scene.bodyHalf.y - half.y) < 0.04, "\(scene.bodyHalf)")
    #expect(abs(scene.bodyCorner - 0.3359) < 0.001)
  }

  /// Each trace as the mock-up draws it, in points: where it starts, the height it runs at and where it goes in.
  /// Sideways the mock-up lets Up, Down, Right and Select cross. Here they run a few points lower or higher.
  @Test(arguments: [
    (
      Screen.approved, dock: 436.2,
      [
        [348, 616.9, 458.4, 242.6], [268, 652.9, 463.6, 222.1], [165.5, 783.8, 471.4, 201.6],
        [227.5, 783.8, 466.2, 211.9], [150.9, 641.8, 468.8, 191.4], [36.1, 641.8, 458.4, 150.4],
        [92, 593, 463.6, 170.9], [105, 690.7, 466.2, 181.1], [309, 507.2, 461, 232.3], [72.9, 507.2, 461, 160.7],
      ]
    ),
    (
      .approvedSideways, 131.2,
      [
        [814.4, 279.7, 146.9, 99.6], [749.1, 315.7, 151.7, 88.4], [102, 182.2, 156.5, 77.2],
        [755, 182.2, 149.3, 94], [121.1, 303, 154.1, 82.8], [30, 303, 146.9, 60.4], [66.5, 263.8, 161.3, 66],
        [80.5, 342.3, 158.9, 71.6], [833, 54, 144.5, 105.2], [19, 54, 144.5, 54.8],
      ]
    ),
  ])
  func theTracesRunWhereTheMockUpDrawsThem(screen: Screen, dock: Double, traces: [[Double]]) {
    let places = Places(screen)
    let scene = places.layout.scene
    /// Traces are drawn straight, so further from the eye they lie further apart.
    func shown(_ x: Float, _ y: Float) -> CGPoint {
      places.shown(
        x * (1 + y * sin(ControllerScene.tilt) / ControllerScene.eye), y, height: places.layout.isSideways ? 0.055 : 0)
    }
    for (index, (trace, points)) in zip(scene.traces, traces).enumerated() {
      let (start, end) = (shown(trace.start.x, trace.start.y), shown(trace.pin, trace.run))
      let far = zip([start.x, start.y, end.y, end.x].map(Double.init), points).map { abs($0 - $1) }.max() ?? 99
      #expect(far < 0.5, "\(index): \(start) \(end)")
    }
    #expect(abs(shown(0, scene.dock.y).y - dock) < 0.5)
  }

  /// The top is level for this far each way from the middle, then falls at 10°.
  @Test(arguments: [(Screen.approved, Float(0.4275)), (.approvedSideways, 2.2748)])
  func theBodysShouldersStartWhereTheMockUpsDo(screen: Screen, shoulder: Float) {
    #expect(abs(screen.layout().scene.shoulder - shoulder) < 0.001)
  }
}
