import CartridgeKit
import Foundation
import Testing

struct Screen: CustomTestStringConvertible {
  let size: CGSize
  let safeArea: Insets
  var testDescription: String { "\(Int(size.width)) × \(Int(size.height))" }

  func layout(scale: Double = 1, lift: Double = 0.5) -> ControllerLayout {
    ControllerLayout(size: size, safeArea: safeArea, scale: scale, lift: lift)
  }

  init(_ width: CGFloat, _ height: CGFloat, _ safeArea: Insets) {
    (size, self.safeArea) = (CGSize(width: width, height: height), safeArea)
  }

  static let approved = Screen(393, 852, Insets(top: 59, bottom: 34))
  static let short = Screen(320, 480, Insets(top: 20))
  static let approvedSideways = Screen(852, 393, Insets(leading: 59, bottom: 21, trailing: 59))
  static let upright = [
    Screen(320, 568, Insets(top: 20)), Screen(375, 667, Insets(top: 20)),
    Screen(375, 812, Insets(top: 50, bottom: 34)), approved,
    Screen(402, 874, Insets(top: 62, bottom: 34)), Screen(440, 956, Insets(top: 62, bottom: 34)),
  ]
  static let sideways = [
    Screen(568, 320, Insets()), Screen(667, 375, Insets()),
    Screen(812, 375, Insets(leading: 50, bottom: 21, trailing: 50)), approvedSideways,
    Screen(874, 402, Insets(leading: 62, bottom: 21, trailing: 62)),
    Screen(956, 440, Insets(leading: 62, bottom: 21, trailing: 62)),
    // An iPhone 13 mini that shows everything larger.
    Screen(693, 320, Insets(leading: 43, bottom: 18, trailing: 43)),
  ]
  static let all = upright + sideways
  /// Short for how wide they are: the shortest promised, and an iPhone Duo folded and open. Folded, its simulator has
  /// the camera and the clock in a column of 84 points. How it is open isn't measured, so several edges are tried.
  static let tight = [
    Screen(375, 553, Insets(top: 20)), Screen(375, 553, Insets()), Screen(375, 553, Insets(top: 20, bottom: 34)),
    Screen(466, 678, Insets(bottom: 34, trailing: 84)), Screen(466, 678, Insets()),
    Screen(466, 678, Insets(top: 50, bottom: 34)),
    Screen(669, 951, Insets(top: 82, bottom: 34)), Screen(669, 951, Insets()),
    Screen(669, 951, Insets(top: 50, bottom: 34)),
    // Folded, with the column on the other side.
    Screen(466, 678, Insets(leading: 84, bottom: 34)),
  ]
  /// Folded and open iPhone Duo sideways, with the 84-point column tried on every edge when folded.
  static let duoSideways = [
    Screen(678, 466, Insets(top: 84)), Screen(678, 466, Insets(bottom: 84)),
    Screen(678, 466, Insets(leading: 84)), Screen(678, 466, Insets(trailing: 84)),
    Screen(951, 669, Insets(top: 82, bottom: 34)), Screen(951, 669, Insets(leading: 82, bottom: 34)),
    Screen(951, 669, Insets(bottom: 34, trailing: 82)), Screen(951, 669, Insets()),
  ]
  static let every = all + tight + duoSideways
}

private let settings: [(scale: Double, lift: Double)] = [0.85, 1, 1.2].flatMap { scale in
  [0, 0.5, 1].map { (scale, $0) }
}

private func isClose(_ a: CGRect, _ b: CGRect, within limit: CGFloat = 0.6) -> Bool {
  max(abs(a.minX - b.minX), abs(a.minY - b.minY), abs(a.maxX - b.maxX), abs(a.maxY - b.maxY)) <= limit
}

private func around(_ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ height: CGFloat) -> CGRect {
  CGRect(x: x - width / 2, y: y - height / 2, width: width, height: height)
}

@Suite struct InputLayoutTests {
  @Test func theApprovedScreenLooksAsApproved() {
    let layout = Screen.approved.layout()
    #expect(isClose(layout.gameFrame, CGRect(x: 0, y: 49, width: 393, height: 262)))
    #expect(isClose(layout.cartridge, CGRect(x: 132.8, y: 318.8, width: 127.4, height: 80.6)))
    #expect(isClose(layout.roundKey, around(196.5, 510.7, 52, 52)))
    #expect(isClose(layout.attachedGameFrame, CGRect(x: 0, y: 307.5, width: 393, height: 262)))
    #expect(isClose(layout.attachedRoundKey, around(292.5, 640.3, 52, 52)))
    #expect(abs(layout.attachedDockFrame.minY + 148 * 0.6 - 660.7) < 0.6)
    #expect(isClose(square(layout.dpad), around(96, 658.6, 164, 164)))
    let expected = [
      (KeySet.a, around(342, 637.6, 64, 58.9), around(342, 637.6, 74, 74)),
      (.b, around(268, 673.6, 64, 58.9), around(268, 673.6, 74, 74)),
      (.select, around(165.5, 794, 46, 29), around(165.5, 794, 60, 44)),
      (.start, around(227.5, 794, 46, 29), around(227.5, 794, 60, 44)),
      (.r, around(319, 479.2, 104, 34), around(319, 479.2, 120, 52)),
      (.l, around(74, 479.2, 104, 34), around(74, 479.2, 120, 52)),
    ]
    for (area, (key, drawn, touch)) in zip(layout.keys, expected) {
      #expect(area.key == key)
      #expect(isClose(area.drawn, drawn) && isClose(area.touch, touch), "\(area)")
    }
  }

  @Test func uprightDynamicIslandTightensTopClearanceAndPreservesNonIslandScreens() {
    #expect(Screen.approved.layout().gameFrame.minY == 49)
    #expect(Screen.upright[4].layout().gameFrame.minY == 52)
    #expect(Screen.upright[5].layout().gameFrame.minY == 52)
    // Notch, non-notch, and Duo screens keep their full top safe-area inset.
    #expect(Screen.upright[2].layout().gameFrame.minY == 50)
    #expect(Screen.upright[1].layout().gameFrame.minY == 20)
    #expect(Screen.tight[6].layout().gameFrame.minY == 82)
  }

  /// `cartridge` is how wide it is drawn. The thumbs' keys are where they were when it was larger.
  /// Only on the shortest screen had they made room for it, so there they are now 4 points higher and a little larger.
  @Test(arguments: [
    (Screen.approved, cartridge: 124.8, dpad: around(96, 658.6, 164, 164), a: CGPoint(x: 342, y: 637.6),
      b: CGPoint(x: 268, y: 673.6), select: CGPoint(x: 165.5, y: 794)),
    (Screen.upright[4], 127.7, around(98.2, 676.2, 167.8, 167.8), CGPoint(x: 349.8, y: 654.7),
      CGPoint(x: 274.1, y: 691.5), CGPoint(x: 169.3, y: 815.5)),
    (Screen.upright[5], 139.7, around(107.5, 739.5, 183.6, 183.6), CGPoint(x: 382.9, y: 716),
      CGPoint(x: 300.1, y: 756.3), CGPoint(x: 185.3, y: 895.1)),
    (Screen.upright[1], 109.9, around(88.3, 546.2, 149.8, 149.8), CGPoint(x: 327.8, y: 527),
      CGPoint(x: 260.3, y: 559.9), CGPoint(x: 157.9, y: 643.1)),
    (Screen.upright[0], 89.9, around(71.8, 461.9, 120.9, 120.9), CGPoint(x: 281.3, y: 446.5),
      CGPoint(x: 226.8, y: 473), CGPoint(x: 134.8, y: 544.4)),
    (Screen.upright[2], 119.1, around(91.6, 627.5, 156.5, 156.5), CGPoint(x: 326.3, y: 607.4),
      CGPoint(x: 255.7, y: 641.8), CGPoint(x: 157.9, y: 754.1)),
  ])
  func theCartridgeIsSmallAndTheThumbsKeysStayWhereTheyWere(
    screen: Screen, cartridge: Double, dpad: CGRect, a: CGPoint, b: CGPoint, select: CGPoint
  ) {
    let layout = screen.layout()
    #expect(abs(layout.dockFrame.width * 192 / 260 - CGFloat(cartridge)) < 0.1)
    #expect(isClose(square(layout.dpad), dpad, within: 0.2))
    for (area, place) in zip(layout.keys, [a, b, select]) {
      #expect(abs(area.touch.midX - place.x) < 0.1 && abs(area.touch.midY - place.y) < 0.1, "\(area)")
    }
  }

  /// This screen is shorter than any iPhone's. 62.5 points is as small as the cartridge ever was.
  @Test func onTheShortestScreenTheCartridgeIsNoSmallerThanBefore() {
    let layout = Screen.short.layout()
    #expect(abs(layout.dockFrame.width * 192 / 260 - 62.5) < 0.1)
  }

  /// No iPhone that runs the app is narrower than 375 points.
  @Test(arguments: Screen.upright.dropFirst()) func theTracesRunApartBetweenTheDockAndTheBody(screen: Screen) {
    let layout = screen.layout()
    let runs = layout.scene.traces.map { trace in
      layout.scene.onScreen([0, trace.run], height: 0, in: layout.sceneFrame).y
    }
    #expect(runs.allSatisfy { $0 > layout.dockFrame.maxY - 48 * layout.dockFrame.width / 260 }, "\(runs)")
    #expect(runs.max()! < layout.body.minY - 3, "\(runs) \(layout.body.minY)")
    // The shader's dark groove is 0.019 wide. The bright edges beside it may meet, but the grooves stay apart.
    let rows = Set(layout.scene.traces.map(\.run)).sorted()
    #expect(zip(rows, rows.dropFirst()).allSatisfy { $1 - $0 > 0.019 || $1 - $0 < 0.001 }, "\(rows)")
  }

  @Test func theApprovedScreenLooksAsApprovedSideways() {
    let layout = Screen.approvedSideways.layout()
    #expect(isClose(layout.gameFrame, CGRect(x: 138, y: 4.5, width: 576, height: 384)))
    #expect(isClose(layout.cartridge, CGRect(x: 36, y: 73.5, width: 88, height: 54.2)))
    #expect(isClose(layout.roundKey, around(784, 116.7, 54, 54)))
    #expect(isClose(layout.attachedGameFrame, CGRect(x: 131.25, y: 0, width: 589.5, height: 393)))
    #expect(isClose(square(layout.dpad), around(71.5, 316.5, 133, 133)))
    let expected = [
      (KeySet.a, around(814.4, 297.5, 55.3, 50.9), around(814.4, 297.5, 65.3, 65.3)),
      (.b, around(749.1, 333.5, 55.3, 50.9), around(749.1, 333.5, 65.3, 65.3)),
      (.select, around(102, 191.6, 44, 27), around(102, 191.6, 60, 44)),
      (.start, around(750, 191.6, 44, 27), around(750, 191.6, 60, 44)),
      (.r, around(784, 44.6, 102, 27), around(784, 44.6, 120, 50)),
      (.l, around(68, 44.6, 102, 27), around(68, 44.6, 120, 50)),
    ]
    for (area, (key, drawn, touch)) in zip(layout.keys, expected) {
      #expect(area.key == key)
      #expect(isClose(area.drawn, drawn) && isClose(area.touch, touch), "\(area)")
    }
  }

  @Test func settingsOutsideTheirRangeAreHeldToIt() {
    for screen in [Screen.approved, .approvedSideways] {
      #expect(screen.layout(scale: 0.5) == screen.layout(scale: 0.85))
      #expect(screen.layout(scale: 2) == screen.layout(scale: 1.2))
      #expect(screen.layout(lift: -1) == screen.layout(lift: 0))
      #expect(screen.layout(lift: 2) == screen.layout(lift: 1))
    }
  }

  @Test func aControllersGameStaysInsideWideSafeEdges() {
    let layout = ControllerLayout(
      size: Screen.approvedSideways.size, safeArea: Insets(leading: 200, trailing: 200), scale: 1, lift: 0.5)
    #expect(layout.attachedGameFrame.minX >= 200 && layout.attachedGameFrame.maxX <= 652)
  }

  /// Only the scene holds these five sizes. Keys nearer the eye than the middle show up to 7% larger.
  @Test(arguments: [
    (Screen.approved, arrow: CGSize(width: 51.9, height: 47.8), round: CGSize(width: 42, height: 38.7)),
    (.approvedSideways, arrow: CGSize(width: 41.7, height: 38.4), round: CGSize(width: 40, height: 36.8)),
  ])
  func theArrowsAndTheRoundKeyAreDrawnAsApproved(screen: Screen, arrow: CGSize, round: CGSize) {
    let layout = screen.layout()
    for (index, size) in [(4, arrow), (5, arrow), (6, arrow), (7, arrow), (10, round)] {
      let key = layout.scene.keys[index]
      let onTable = (CGFloat(key.half.x) * 262, CGFloat(key.half.y * cos(ControllerScene.tilt)) * 262)
      #expect(abs(onTable.0 - size.width) < 0.05 && abs(onTable.1 - size.height) < 0.05, "\(index): \(onTable)")
      func shown(_ x: Float, _ y: Float) -> CGPoint {
        layout.scene.onScreen(key.centre + SIMD2(x, y) * key.half, in: layout.sceneFrame)
      }
      let onScreen = (shown(1, 0).x - shown(-1, 0).x, shown(0, -1).y - shown(0, 1).y)
      let grows = max(abs(onScreen.0 / size.width - 1), abs(onScreen.1 / size.height - 1))
      #expect(grows < 0.07, "\(index): \(onScreen)")
    }
  }

  /// How wide everything is laid out: all there is between the edges, or as much as leaves the keys their size.
  @Test(arguments: zip(Screen.tight, [332, 351.5, 298, 382, 466, 392.5, 601, 669, 628, 382] as [CGFloat]))
  func onAShortScreenEverythingIsNarrowerAndInTheMiddle(screen: Screen, width: CGFloat) {
    let middle = (screen.safeArea.leading + screen.size.width - screen.safeArea.trailing) / 2
    for (scale, lift) in settings {
      let layout = screen.layout(scale: scale, lift: lift)
      #expect(abs(layout.gameFrame.width - width) < 2, "\(layout.gameFrame)")
      #expect(layout.dpad.radius * 2 / 3 >= 43.999, "a direction is \(layout.dpad.radius * 2 / 3)")
      let parts = [
        layout.gameFrame, layout.body, layout.sceneFrame, layout.dockFrame, layout.roundKey, layout.attachedGameFrame,
      ]
      #expect(parts.allSatisfy { abs($0.midX - middle) < 0.01 }, "\(parts)")
      #expect(abs(layout.dpad.centre.x - layout.dpad.radius - 14 * width / 393 - layout.gameFrame.minX) < 1)
    }
  }

  @Test(arguments: Screen.upright) func aScreenWithRoomIsUsedToItsEdges(screen: Screen) {
    for layout in settings.map({ screen.layout(scale: $0.scale, lift: $0.lift) }) {
      #expect(layout.gameFrame.minX == 0 && layout.gameFrame.width == screen.size.width)
      #expect(layout.sceneFrame.minX == 0 && layout.sceneFrame.width == screen.size.width)
    }
  }

  @Test(arguments: Screen.every)
  func everyAreaIsAtLeast44PointsAndNoneOverlap(screen: Screen) {
    for (scale, lift) in settings {
      let layout = screen.layout(scale: scale, lift: lift)
      let areas = layout.keys.map(\.touch) + [square(layout.dpad), layout.roundKey, layout.cartridge]
      // Standard sideways iPhones share only a centred island and a thin Home bar.
      let sides = safeBounds(for: screen, isSideways: layout.isSideways)
      let whole = CGRect(
        x: sides.leading, y: sides.top,
        width: screen.size.width - sides.leading - sides.trailing,
        height: screen.size.height - sides.top - sides.bottom)
      let attached = [layout.attachedRoundKey, layout.attachedCartridge]
      #expect(attached.allSatisfy(whole.insetBy(dx: -0.01, dy: -0.01).contains), "\(attached)")
      for (index, area) in areas.enumerated() {
        #expect(area.width >= 43.999 && area.height >= 43.999, "\(index) \(area)")
        #expect(whole.insetBy(dx: -0.01, dy: -0.01).contains(area), "\(index) \(area)")
        for other in areas[(index + 1)...] {
          let shared = area.intersection(other)
          #expect(shared.isNull || shared.width < 0.01 || shared.height < 0.01, "\(scale) \(lift): \(area) \(other)")
        }
        #expect(isApart(area, layout.gameFrame), "\(index) covers the game at \(scale), \(lift)")
      }
    }
  }

  @Test(arguments: Screen.every)
  func gameKeepsThreeToTwoAndFitsTheSafeArea(screen: Screen) {
    for layout in settings.map({ screen.layout(scale: $0.scale, lift: $0.lift) }) {
      for game in [layout.gameFrame, layout.attachedGameFrame] {
        #expect(abs(game.width / game.height - 1.5) < 0.001)
        #expect(game.minX >= screen.safeArea.leading && game.maxX <= screen.size.width - screen.safeArea.trailing)
        let top = game == layout.gameFrame ? uprightTopClearance(for: screen, isSideways: layout.isSideways) : screen.safeArea.top
        #expect(game.minY >= top)
        // Standard sideways iPhones let only the Home bar's thin line cross the picture.
        let bottom = safeBounds(for: screen, isSideways: layout.isSideways).bottom
        #expect(game.maxY <= screen.size.height - bottom)
      }
    }
  }

  @Test(arguments: Screen.every)
  func touchAreasSitOverWhatIsDrawn(screen: Screen) {
    for (scale, lift) in settings {
      let layout = screen.layout(scale: scale, lift: lift)
      #expect(layout.scene.keys.count == 11)
      for key in layout.scene.keys {
        let dpad = square(layout.dpad)
        let area = layout.keys.first { $0.key == key.key }?.touch ?? (key.key.isEmpty ? layout.roundKey : dpad)
        for corner in [SIMD2<Float>(-1, -1), [1, -1], [-1, 1], [1, 1]] {
          let flat = corner * key.half
          let (sine, cosine) = (sin(key.angle), cos(key.angle))
          let turned = SIMD2(flat.x * cosine - flat.y * sine, flat.x * sine + flat.y * cosine)
          let shown = layout.scene.onScreen(key.centre + turned, in: layout.sceneFrame)
          #expect(area.insetBy(dx: -0.5, dy: -0.5).contains(shown), "\(key.key) \(shown) \(area)")
        }
        let middle = layout.scene.onScreen(key.centre, in: layout.sceneFrame)
        let edge = layout.scene.onScreen(key.centre + SIMD2(key.half.x, 0), in: layout.sceneFrame)
        let top = layout.scene.onScreen(key.centre + SIMD2(0, key.half.y), in: layout.sceneFrame)
        if let drawn = layout.keys.first(where: { $0.key == key.key })?.drawn {
          // Key half-sizes ignore camera depth, so projected edge drift grows with key size on tall scenes.
          #expect(abs(middle.x - drawn.midX) < 0.5 && abs(middle.y - drawn.midY) < 0.5)
          #expect(
            abs(edge.x - drawn.maxX) < max(2, 0.05 * drawn.width)
              && abs(top.y - drawn.minY) < max(2, 0.05 * drawn.height),
            "\(key.key) \(edge) \(top) \(drawn)")
        } else if !key.key.isEmpty {
          let away = CGSize(width: middle.x - dpad.midX, height: middle.y - dpad.midY)
          let side: [KeySet: (CGFloat, CGFloat)] = [.right: (1, 0), .left: (-1, 0), .up: (0, -1), .down: (0, 1)]
          let (x, y) = side[key.key] ?? (0, 0)
          let out = layout.dpad.radius * 0.643
          #expect(abs(away.width - x * out) < 1 && abs(away.height - y * out * 0.921) < 1, "\(key.key) \(away)")
        }
      }
    }
  }

  @Test func scaleStopsWhereTheKeysNoLongerFit() {
    let layout = Screen.approved.layout(scale: 1.2)
    #expect(layout.dpad.radius > 82 * 1.05 && layout.dpad.radius < 82 * 1.2)
    let sideways = Screen.approvedSideways.layout(scale: 1.2)
    #expect(sideways.dpad.radius > 66.5 * 1.05 && sideways.dpad.radius < 66.5 * 1.2, "the camera is above A")
    let largest: CGFloat = 66.5 * 1.2 * 375 / 393
    #expect(abs(Screen.sideways[1].layout(scale: 1.2).dpad.radius - largest) < 0.001, "no camera there")
  }

  @Test func liftRaisesTheThumbsKeysWhereThereIsRoom() {
    let heights = { (screen: Screen) in [0, 0.5, 1].map { screen.layout(lift: $0).dpad.centre.y } }
    let tall = heights(Screen.upright[5])
    #expect(tall[0] > tall[1] && tall[1] > tall[2])
    let approved = heights(.approved)
    #expect(approved[0] > approved[1])
    let sideways = heights(.approvedSideways)
    #expect(sideways[1] > sideways[2] + 5)
  }

  @Test(arguments: Screen.every)
  func aRealControllersGameLeavesTheRestInSight(screen: Screen) {
    let layout = screen.layout()
    #expect(isApart(layout.attachedRoundKey, layout.attachedGameFrame))
    #expect(isApart(layout.attachedRoundKey, layout.attachedDockFrame))
    if layout.isSideways { #expect(isApart(layout.cartridge, layout.attachedGameFrame)) }
    #expect(layout.attachedGameFrame.width >= layout.gameFrame.width - 0.01)
  }

  /// Worked out apart from this code, with the vectors of the desktop's `toScene`, with its eye 20 away and level with the middle.
  @Test func theCameraIsTheDesktops() {
    let scene = Screen.approved.layout().scene
    let frame = CGRect(x: 0, y: 0, width: 2000 * CGFloat(scene.halfWidth), height: 2000)
    for (point, x, y) in [
      (SIMD2<Float>(0, 0), 0.0, 102.4758), (SIMD2(1, 0), 1012.1190, 102.4758),
      (SIMD2(0, 1), 0, 1014.7024), (SIMD2(-1, -1), -1032.4656, -846.4279),
    ] {
      let shown = scene.onScreen(point, in: frame)
      #expect(abs(shown.x - frame.midX - x) < 0.05 && abs(frame.midY - shown.y - y) < 0.05, "\(point) \(shown)")
    }
  }

  @Test(arguments: Screen.every)
  func tracesDontCrossOnTheirWayIntoTheDock(screen: Screen) {
    for (scale, lift) in settings {
      let scene = screen.layout(scale: scale, lift: lift).scene
      let (traces, dock) = (scene.traces.sorted { $0.start.x < $1.start.x }, scene.dock.y)
      #expect(traces.count == 10)
      for (left, right) in zip(traces, traces.dropFirst()) { #expect(left.pin < right.pin) }
      for (index, trace) in traces.enumerated() {
        for (other, crossed) in traces.enumerated() where other != index {
          // Another trace stands in the way where it goes up through this one.
          for (x, from) in [(crossed.start.x, crossed.start.y), (crossed.pin, dock)] {
            let isBetween = x > min(trace.start.x, trace.pin) && x < max(trace.start.x, trace.pin)
            let isReached = min(from, crossed.run) <= trace.run && max(from, crossed.run) >= trace.run
            #expect(!(isBetween && isReached), "\(index) crosses \(other) at \(scale), \(lift)")
          }
        }
      }
    }
  }
}

func square(_ pad: Pad) -> CGRect { around(pad.centre.x, pad.centre.y, 2 * pad.radius, 2 * pad.radius) }

private func safeBounds(for screen: Screen, isSideways: Bool) -> Insets {
  let s = screen.safeArea
  let isIsland = isSideways && s.top == 0 && s.bottom <= 21 && s.leading == s.trailing && s.leading <= 68
  return isIsland ? Insets() : s
}

private func uprightTopClearance(for screen: Screen, isSideways: Bool) -> CGFloat {
  let s = screen.safeArea
  let isDynamicIsland = !isSideways && s.leading == 0 && s.trailing == 0 && s.top >= 59 && s.top <= 68
  return isDynamicIsland ? s.top - 10 : s.top
}

private func isApart(_ a: CGRect, _ b: CGRect) -> Bool {
  let shared = a.intersection(b)
  return shared.isNull || shared.width < 0.01 || shared.height < 0.01
}
