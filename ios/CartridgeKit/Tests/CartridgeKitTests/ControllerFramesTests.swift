@testable import CartridgeKit
import CoreGraphics
import Testing

/// Refreshes the screen 60 times a second and keeps what was drawn.
private struct Screenful {
  var frames: ControllerFrames
  var time = 100.0
  var input = InputMixer()
  /// Seconds the graphics chip needs for one whole frame at full size.
  var cost = 0.004
  private(set) var drawn: [(time: Double, picture: ControllerRenderer.Picture, step: ControllerRenderer.Step)] = []

  init(_ screen: Screen = .tall, isAttached: Bool = false, isCalm: Bool = false) {
    frames = ControllerFrames(Self.stage(screen, isAttached: isAttached, isCalm: isCalm))
  }

  static func stage(_ screen: Screen, isAttached: Bool = false, isCalm: Bool = false) -> ControllerFrames.Stage {
    .init(
      layout: screen.layout(), size: screen.size, ratio: 3, scheme: Scheme.all[0], isAttached: isAttached, isCalm: isCalm)
  }

  mutating func touch(_ keys: KeySet) {
    input.touch(keys, at: time)
    frames.hold(input, roundKey: false, at: time)
  }

  /// Forgets what was drawn before.
  mutating func run(_ seconds: Double) {
    drawn = []
    for _ in 0..<Int((seconds * 60).rounded()) {
      time += 1.0 / 60
      guard let (picture, step) = frames.next(at: time) else { continue }
      drawn.append((time, picture, step))
      frames.took(cost * step.share, for: step)
    }
  }

  /// The next refresh, before the graphics chip has done its part.
  mutating func next() -> ControllerRenderer.Step? {
    time += 1.0 / 60
    return frames.next(at: time)?.step
  }

  /// How often it tries when nothing works.
  mutating func failures() -> Int {
    (0..<100).prefix { _ in
      guard next() != nil else { return false }
      frames.failed()
      return true
    }.count
  }

  var steps: [ControllerRenderer.Step] { drawn.map(\.step) }
  func last() throws -> ControllerRenderer.Picture { try #require(drawn.last).picture }
  func lastTime() throws -> Double { try #require(drawn.last).time }
}

extension ControllerRenderer.Step {
  fileprivate var isResting: Bool { if case .resting = self { true } else { false } }

  /// How much of a whole frame it draws.
  fileprivate var share: Double {
    switch self {
    case .fresh(let scale), .moving(let scale): scale * scale
    case .resting(_, let scale, _, let strips): scale * scale / Double(strips)
    }
  }
}

struct LookControllerFramesTests {
  @Test func theFirstPictureReplacesWhatWasThereAndThenTwelveMakeItSmooth() {
    var screen = Screenful()
    screen.run(1)
    #expect(screen.steps.first == .fresh(scale: 0.5))
    #expect(screen.steps.suffix(12) == (1...12).map { .resting($0) })
  }

  @Test(arguments: [false, true]) func nothingIsDrawnASecondAfterTheLastPress(isCalm: Bool) throws {
    var screen = Screenful(isCalm: isCalm)
    screen.run(1)
    screen.touch(.l)
    screen.run(3)
    #expect(screen.steps.first == .moving(scale: 0.5))
    #expect(try screen.lastTime() < screen.time - 1, "a key that stays held is at rest too")
    let release = screen.time
    screen.touch([])
    screen.run(3)
    #expect(screen.steps.last == .resting(12))
    #expect(try screen.lastTime() - release < 1.05)
  }

  /// However long the graphics chip needs for a frame. Sideways the light takes .6 s longer to reach the dock.
  @Test(arguments: [(Screen.tall, 1.5), (.tallSideways, 2.1)], [0.004, 0.02, 0.04, 0.1])
  func onAnyPhoneDrawingStopsSoonAfterTheLastPress(place: (screen: Screen, limit: Double), cost: Double) throws {
    var screen = Screenful(place.screen)
    screen.cost = cost
    screen.run(5)
    screen.touch(.l)
    screen.run(5)
    let release = screen.time
    screen.touch([])
    screen.run(5)
    #expect(try screen.lastTime() - release < place.limit)
    let resting = screen.steps.filter(\.isResting)
    #expect(resting.count <= 24 && resting.allSatisfy { cost * $0.share <= 0.0061 }, "\(resting)")
    guard case .resting(2..., _, let strip, let strips)? = resting.last else {
      Issue.record("fewer than two frames are mixed")
      return
    }
    #expect(strip == strips - 1, "the last frame is whole")
  }

  /// Its longest trace takes a second to run.
  @Test func sidewaysTheLightReachesTheDockBeforeDrawingStops() throws {
    var screen = Screenful(.tallSideways)
    screen.run(1)
    screen.touch(.l)
    screen.run(0.2)
    let release = screen.time
    screen.touch([])
    screen.run(3)
    #expect(try screen.lastTime() - release < 1.6)
  }

  @Test func aTapShorterThanAFrameStillLightsItsKey() throws {
    var screen = Screenful()
    screen.run(1)
    screen.touch(.a)
    screen.time += 0.002
    screen.touch([])
    // The next refresh comes late, when the tap has run out.
    screen.time += 0.2
    screen.run(1)
    #expect(screen.drawn.contains { $0.picture.pose.glow[0] > 0.5 })
    #expect(try screen.last().pose.glow[0] == 0)
  }

  @Test func withReduceMotionNoGhostOfTheLastPictureIsLeft() throws {
    var screen = Screenful(isCalm: true)
    screen.run(1)
    screen.touch(.a)
    screen.run(1)
    let rest = try #require(screen.steps.firstIndex(of: .resting(1)))
    #expect(screen.steps[rest - 1] == .fresh(scale: 0.5))
  }

  /// Whatever happens: with Reduce Motion the first picture is of the end.
  @Test(arguments: [false, true]) func withReduceMotionNothingTravels(isCalm: Bool) throws {
    let changes: [(name: String, change: (inout Screenful) -> Void)] = [
      ("a key", { $0.touch(.right) }), ("the key let go", { $0.touch([]) }),
      ("the cartridge out", { $0.frames.move(.pullOut) }), ("the cartridge in", { $0.frames.move(.pressIn) }),
      ("a controller", { $0.frames.show(Screenful.stage(.tall, isAttached: true, isCalm: isCalm)) }),
      ("a controller leaving", { $0.frames.show(Screenful.stage(.tall, isCalm: isCalm)) }),
    ]
    var screen = Screenful(isCalm: isCalm)
    screen.run(3)
    for (name, change) in changes {
      change(&screen)
      screen.run(3)
      let moving = screen.steps.filter { if case .moving = $0 { true } else { false } }.count
      #expect(isCalm ? moving <= 1 : moving > 4, "\(name): \(moving)")
      let (first, end) = (try #require(screen.drawn.first).picture.pose, try screen.last().pose)
      if isCalm { #expect((first.seat, first.lift) == (end.seat, end.lift), "\(name)") }
    }
  }

  @Test func aTurnOfThePhoneReplacesThePicture() throws {
    var screen = Screenful()
    screen.run(1)
    screen.touch(.a)
    screen.run(0.1)
    screen.frames.show(Screenful.stage(.tallSideways))
    screen.run(0.1)
    #expect(screen.steps.first == .fresh(scale: 0.5))
    #expect(try #require(screen.drawn.first).picture.size == Screen.tallSideways.size)
  }

  @Test func withAControllerTheGameMovesWhenTheKeysAreDownAndThenNothingIsDrawn() throws {
    var screen = Screenful()
    screen.run(1)
    screen.frames.show(Screenful.stage(.tall, isAttached: true))
    #expect(!screen.frames.areKeysDown)
    screen.run(3)
    #expect(screen.frames.areKeysDown)
    let layout = Screen.tall.layout()
    let moved = try #require(screen.drawn.firstIndex { $0.picture.hole.midY > layout.gameFrame.midY + 1 })
    #expect(screen.steps[moved] == .fresh(scale: 0.5))
    #expect(screen.drawn[moved].picture.pose.lift <= -0.31 && screen.drawn[moved - 1].picture.pose.lift > -0.31)
    #expect(try screen.lastTime() < screen.time - 1)

    var input = InputMixer()
    input.pad(PadState(pressed: [.south]), map: .nintendo)
    screen.frames.hold(input, roundKey: true, at: screen.time)
    screen.run(1)
    #expect(screen.drawn.isEmpty, "nothing left to light")

    screen.frames.show(Screenful.stage(.tall))
    screen.run(0.1)
    let back = try #require(screen.drawn.first)
    #expect(!screen.frames.areKeysDown && back.step == .fresh(scale: 0.5))
    #expect(
      back.picture.hole.minY == 0 && abs(back.picture.hole.maxY - layout.gameFrame.maxY) < 1,
      "the game is back before the keys")
  }

  @Test func aControllerThatWasThereFromTheStartHasNoKeysToPutAway() {
    var screen = Screenful(isAttached: true)
    screen.run(1)
    #expect(!screen.drawn.isEmpty && screen.drawn.allSatisfy { $0.picture.pose.lift <= -0.31 })
    #expect(screen.frames.areKeysDown)
  }

  /// The flat one moves the game at once, and the finished one mustn't move it back when it takes over.
  @Test func aControllerThatCameBehindTheFlatOneHasNoKeysToPutAwayEither() {
    var new = Screenful()
    new.frames.show(Screenful.stage(.tall, isAttached: true))
    var covered = Screenful()
    covered.run(1)
    covered.frames.cover()
    covered.frames.show(Screenful.stage(.tall, isAttached: true))
    for var screen in [new, covered] {
      screen.run(1)
      #expect(!screen.drawn.isEmpty && screen.drawn.allSatisfy { $0.picture.pose.lift <= -0.31 })
      #expect(screen.frames.areKeysDown)
    }
  }

  // MARK: The dock

  @Test func theCartridgeStandsInItsDockAndFadesOutBeforeItMoves() throws {
    var screen = Screenful()
    screen.run(1)
    let (layout, last) = (Screen.tall.layout(), try screen.last())
    let dock = try #require(last.dock)
    #expect(dock.frame == layout.dockFrame && dock.fade == 1 && dock.seat == 2 && dock.dip == 0)

    func docks(attached: Bool) throws -> [DockRenderer.Picture] {
      screen.frames.show(Screenful.stage(.tall, isAttached: attached))
      screen.run(3)
      return try screen.drawn.map { try #require($0.picture.dock) }
    }
    let leaving = try docks(attached: true)
    #expect(leaving.first { $0.fade < 1 }?.frame == layout.dockFrame)
    #expect(leaving.allSatisfy { $0.frame == layout.dockFrame || $0.fade == 0 }, "it is gone before it jumps")
    #expect(leaving.last?.frame == layout.attachedDockFrame)
    let coming = try docks(attached: false)
    #expect(coming.allSatisfy { $0.frame == layout.dockFrame })
    #expect(coming.first.map { $0.fade < 0.2 } == true && coming.last?.fade == 1)
  }

  /// A scene's unit is about 131 points.
  @Test func aKnockPushesTheDockDownByAFewPoints() throws {
    var motion = ControllerMotion(scene: Screen.tall.layout().scene)
    _ = motion.tapCartridge()
    let dips = (0..<60).map { _ in
      _ = motion.advance(1.0 / 60, reduced: false)
      return ControllerFrames.dock(motion.pose, in: Screenful.stage(.tall), isMoved: false).dip
    }
    #expect(try (0.5...4).contains(#require(dips.max())), "\(dips.max() ?? 0)")
  }

  /// The game's picture is moved to whole pixels, so it can be a little smaller than its frame.
  @Test func stoneIsDrawnRightUpToTheGame() throws {
    var screen = Screenful()
    screen.run(1)
    let game = GameRenderer.pixels(in: Screen.tall.layout().gameFrame, scale: 3)
    let hole = try screen.last().hole
    #expect(abs(hole.minX * 3 - game.minX) < 0.01 && abs(hole.maxX * 3 - game.maxX) < 0.01)
  }

  @Test func comingBackDrawsAgain() {
    var screen = Screenful()
    screen.run(1)
    screen.run(1)
    #expect(screen.drawn.isEmpty)
    screen.frames.drawAgain()
    screen.run(1)
    #expect(screen.steps.first == .fresh(scale: 0.5) && screen.steps.last == .resting(12))
  }

  // MARK: On a slow phone

  @Test(arguments: [(0.02, 0.5), (0.04, 0.35), (0.2, 0.25)])
  func noPieceOfWorkKeepsTheGameWaiting(whole: Double, scale: CGFloat) throws {
    var screen = Screenful()
    screen.cost = whole
    screen.run(1)
    screen.touch(.a)
    screen.run(1)
    guard case .moving(let drawn) = try #require(screen.steps.first) else { Issue.record("it isn't moving"); return }
    #expect(abs(drawn - scale) < 0.001)
    screen.run(20)
    let costs = screen.steps.filter(\.isResting).map { whole * $0.share }
    #expect(!costs.isEmpty && costs.allSatisfy { $0 <= 0.0061 }, "\(costs.max() ?? 0)")
  }

  @Test func aMomentsStallBlursOnlyTheNextPress() {
    var screen = Screenful()
    screen.cost = 0.2
    screen.run(1)
    screen.cost = 0.004
    screen.touch(.a)
    screen.run(2)
    screen.touch([])
    screen.run(0.1)
    #expect(screen.steps.first == .moving(scale: 0.5))
  }

  @Test func stripsStartAgainWhenAKeyInterruptsThem() {
    var screen = Screenful()
    screen.cost = 0.05
    screen.run(1.1)
    screen.touch(.a)
    screen.run(10)
    let rest = screen.steps.drop { !$0.isResting }
    var expected: [ControllerRenderer.Step] = []
    guard case .resting(1, 1, 0, let strips)? = rest.first else { Issue.record("\(rest.first as Any)"); return }
    for count in 1...2 { for strip in 0..<strips { expected.append(.resting(count, strip: strip, of: strips)) } }
    #expect(Array(rest) == expected)
  }

  // MARK: When drawing fails

  @Test func aFrameThatFailsIsDrawnAgain() {
    var screen = Screenful()
    screen.run(1)
    #expect(screen.frames.isReady)
    screen.frames.drawAgain()
    for _ in 0..<2 {
      let step = screen.next()
      #expect(step == .fresh(scale: 0.5))
      screen.frames.failed()
    }
    #expect(screen.frames.isReady)
    screen.run(1)
    #expect(screen.steps.first == .fresh(scale: 0.5) && screen.steps.last == .resting(12))
    screen.run(1)
    #expect(screen.drawn.isEmpty)
  }

  @Test func afterThreeFailuresInARowItStopsUntilSomethingChanges() {
    let changes: [(String, (inout Screenful) -> Void)] = [
      ("a key", { $0.touch(.a) }), ("a turn", { $0.frames.show(Screenful.stage(.tallSideways)) }),
      ("coming back", { $0.frames.drawAgain() }),
    ]
    for (name, change) in changes {
      var screen = Screenful()
      screen.run(1)
      screen.touch(.b)
      var failures = screen.failures()
      #expect(failures == 3)
      #expect(!screen.frames.isReady, "the flat one takes over")
      screen.touch(.b)
      screen.frames.show(screen.frames.stage)
      failures = screen.failures()
      #expect(failures == 0, "nothing has changed")
      change(&screen)
      failures = screen.failures()
      #expect(failures == 3, "\(name)")
      change(&screen)
      screen.time += 1
      screen.touch([])
      screen.run(1)
      #expect(screen.frames.isReady && screen.steps.first == .fresh(scale: 0.5), "\(name)")
    }
  }

  @Test func onlyFailuresInARowCount() {
    var screen = Screenful()
    screen.run(1)
    for _ in 0..<5 {
      screen.touch(.a)
      for _ in 0..<2 where screen.next() != nil { screen.frames.failed() }
      screen.touch([])
      screen.run(1)
      #expect(screen.frames.isReady && !screen.drawn.isEmpty)
    }
  }

  // MARK: The flat one

  @Test func afterTheFlatOneCoveredItOnlyANewFrameIsReady() {
    var screen = Screenful()
    #expect(!screen.frames.isReady)
    screen.run(1)
    screen.touch(.a)
    let old = screen.next()
    screen.frames.cover()
    #expect(!screen.frames.isReady)
    screen.frames.took(0.004, for: old ?? .fresh())
    #expect(!screen.frames.isReady, "that one was drawn before")
    let new = screen.next()
    #expect(new == .fresh(scale: 0.5))
    screen.frames.took(0.004, for: .fresh(scale: 0.5))
    #expect(screen.frames.isReady)
  }

  @Test(.enabled(if: canDraw, "this machine has no graphics"))
  func theFlatControllerShowsTheSameKeysHeld() throws {
    var screen = Screenful()
    screen.run(1)
    screen.touch([.a, .up, .l])
    screen.run(2)
    let easel = try Easel(size: screen.frames.stage.size, ratio: 1)
    let finished = try easel.rest(screen.last())
    let flat = Self.flat(screen.frames.stage, held: screen.input.keys(at: screen.time))
    let resting = Self.flat(screen.frames.stage, held: [])
    let dark = try easel.rest(Look.all[0].picture())
    for (index, key) in Screen.tall.layout().scene.keys.prefix(10).enumerated() {
      let at = beside(key)
      let isLit = [0, 6, 9].contains(index)
      #expect((flat.brightness(at) > resting.brightness(at) + 40) == isLit, "key \(index), flat")
      #expect((finished.brightness(at) > dark.brightness(at) + 40) == isLit, "key \(index), finished")
    }
  }

  @Test func theFlatBodyIsAsWideAtItsFootAsAtItsShoulders() {
    let (stage, body) = (Screenful.stage(.tall), Screen.tall.layout().body)
    let drawing = Self.flat(stage, held: [])
    /// How far in from the left the body's edge is brightest.
    func edge(_ y: CGFloat) -> Int {
      (0..<20).max { drawing.brightness(CGPoint(x: $0, y: Int(y))) < drawing.brightness(CGPoint(x: $1, y: Int(y))) }!
    }
    #expect(abs(edge(body.minY + 80) - edge(body.maxY - 60)) <= 1)
  }

  @Test func theFlatOneHasItsCartridgeToo() {
    let stage = Screenful.stage(.tall)
    let (dock, home) = (stage.layout.dockFrame, Self.flat(stage, held: []))
    let unit = dock.width / 260
    /// Blue less red, on the cartridge's left shoulder and above it.
    func blue(_ drawing: Drawing, _ y: CGFloat) -> Int {
      let pixel = (Int(dock.minY + y * unit) * drawing.width + Int(dock.minX + 60 * unit)) * 4
      return Int(drawing.bytes[pixel + 2]) - Int(drawing.bytes[pixel])
    }
    #expect(blue(home, 56) > 40 && blue(home, 36) < 20)
    let out = Self.flat(stage, held: [], seat: 1)
    #expect(blue(out, 36) > 40, "it stands higher")
  }

  @Test func withAControllerTheFlatOneIsGone() {
    let drawing = Self.flat(Screenful.stage(.tall, isAttached: true), held: .a)
    #expect(Set(stride(from: 0, to: drawing.bytes.count, by: 4).map { drawing.bytes[$0] }).count == 1)
  }

  /// A point on the key where its mark isn't.
  private func beside(_ key: ControllerScene.Key) -> CGPoint {
    let layout = Screen.tall.layout()
    let out = SIMD2(key.half.x * 0.78 * cos(key.angle), key.half.x * 0.78 * sin(key.angle))
    return layout.scene.onScreen(key.centre + out, in: layout.sceneFrame)
  }

  private static func flat(_ stage: ControllerFrames.Stage, held: KeySet, seat: Float = 2) -> Drawing {
    var drawing = Drawing(width: Int(stage.size.width), height: Int(stage.size.height))
    drawing.fromTheTop { FlatController.draw(stage, held: held, roundKey: false, seat: seat, in: $0) }
    return drawing
  }
}

extension Drawing {
  /// Draws as UIKit does, with y pointing down.
  fileprivate mutating func fromTheTop(_ draw: (CGContext) -> Void) {
    guard let page = page() else { return }
    page.translateBy(x: 0, y: CGFloat(height))
    page.scaleBy(x: 1, y: -1)
    draw(page)
  }

  fileprivate func brightness(_ at: CGPoint) -> Int {
    let pixel = (Int(at.y) * width + Int(at.x)) * 4
    return bytes[pixel..<pixel + 3].map(Int.init).reduce(0, +)
  }
}
