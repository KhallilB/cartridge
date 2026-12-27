import CartridgeKit
import Testing

/// The most each may move in one picture of 120 a second. The springs' own top speeds are just under these.
private func expectNoJump(
  _ poses: [ControllerPose], from first: ControllerPose, sourceLocation: SourceLocation = #_sourceLocation
) {
  let fields: [(KeyPath<ControllerPose, Float>, String, limit: Float)] = [
    (\.present, "present", 0.1), (\.lift, "lift", 0.033), (\.seat, "seat", 0.1), (\.dockDip, "dockDip", 0.013),
    (\.pitch, "pitch", 0.002), (\.yaw, "yaw", 0.005),
  ]
  for (field, name, limit) in fields {
    let values = ([first] + poses).map { $0[keyPath: field] }
    let step = zip(values, values.dropFirst()).map { abs($1 - $0) }.max() ?? 0
    #expect(step < limit, "\(name) jumps by \(step)", sourceLocation: sourceLocation)
  }
  for (field, name, limit) in [(\ControllerPose.sink, "sink", 0.17), (\.glow, "glow", 0.33)] as [(_, _, Float)] {
    for key in 0..<11 {
      let values = ([first] + poses).map { $0[keyPath: field][key] }
      let step = zip(values, values.dropFirst()).map { abs($1 - $0) }.max() ?? 0
      #expect(step < limit, "\(name) \(key) jumps by \(step)", sourceLocation: sourceLocation)
    }
  }
}

/// Plays the motion at 120 pictures a second.
private struct Film {
  var motion = ControllerMotion(scene: Screen.approved.layout().scene)
  var isMoving = true

  mutating func play(_ seconds: Double) {
    for _ in 0..<Int((seconds * 120).rounded()) { isMoving = motion.advance(1.0 / 120, reduced: false) }
  }

  /// Every pose of the next `seconds`.
  mutating func poses(_ seconds: Double) -> [ControllerPose] {
    (0..<Int((seconds * 120).rounded())).map { _ in
      play(1.0 / 120)
      return motion.pose
    }
  }

  mutating func posesUntilStill() -> [ControllerPose] {
    var poses: [ControllerPose] = []
    repeat { poses += self.poses(1.0 / 120) } while isMoving && poses.count < 1200
    return poses
  }
}

private let bits = Dictionary(uniqueKeysWithValues: KeySet.names.enumerated().map { ($1.key, $0) })

@Suite struct ControllerMotionTests {
  @Test func aHeldKeyLightsAtOnceAndFadesAfterwards() throws {
    let a = try #require(bits[.a])
    var film = Film()
    film.motion.hold(.a, roundKey: false)
    film.play(0.050)
    #expect(film.motion.pose.glow[a] > 0.6)
    #expect(film.motion.pose.sink[a] > 0.6)
    film.play(0.5)
    #expect(film.motion.pose.glow[a] == 1)
    film.motion.hold([], roundKey: false)
    film.play(0.300)
    #expect(film.motion.pose.glow[a] < 0.05)
    #expect(abs(film.motion.pose.sink[a]) < 0.05)
    #expect(film.motion.pose.glow.enumerated().allSatisfy { $0.offset == a || $0.element == 0 })
  }

  @Test func aCartridgeCaughtOnItsWayInDoesNotKnockInTheHand() {
    var film = Film()
    film.motion.dragCartridge(to: 0)
    _ = film.motion.dropCartridge()
    film.play(1.5)
    film.motion.seatCartridge()
    film.play(1.0 / 120)
    film.motion.dragCartridge(to: 1)
    #expect(film.poses(1).allSatisfy { $0.dockDip == 0 })
  }

  @Test func manyKeysTipTheBodyNoFurtherThanHalfAUnit() {
    let scene = Screen.approved.layout().scene
    for (keys, end) in [([.l, .r, .up], 0.5), ([.select, .start, .down], -0.5)] as [(KeySet, Double)] {
      var film = Film(motion: ControllerMotion(scene: scene))
      film.motion.hold(keys, roundKey: false)
      film.play(1)
      let lean = -Double(film.motion.pose.pitch) * Double(scene.bodyHalf.y) / 0.03 / 0.62
      #expect(abs(lean - end) < 1e-4, "\(lean)")
    }
  }

  @Test func eachPressAndReleaseSendsALight() {
    var film = Film()
    film.motion.hold(.b, roundKey: false)
    film.play(0.1)
    film.motion.hold([.b, .up], roundKey: false)
    film.play(0.05)
    let pulses = film.motion.pose.pulses
    #expect(pulses[1].map(\.pressed) == [true])
    #expect(abs(pulses[1][0].age - 0.15) < 1e-5)
    #expect(abs(pulses[6][0].age - 0.05) < 1e-5)
    film.motion.hold([], roundKey: false)
    let released = film.motion.pose.pulses[1]
    #expect(released.map(\.pressed) == [false, true])
    // .34 + .66 × e^(−.15 / .1)
    #expect(abs(released[0].from - 0.48727) < 1e-4)
  }

  /// Light runs 6.5 units a second to the dock, and has faded to 3% after .3 s.
  @Test(arguments: [(Screen.approved, 3.38), (.approvedSideways, 6.67)])
  func lightIsDrawnUntilItHasReachedTheDockAndFaded(screen: Screen, furthest: Double) {
    var film = Film(motion: ControllerMotion(scene: screen.layout().scene))
    film.motion.hold(.a, roundKey: false)
    let seconds = Double(film.posesUntilStill().count) / 120
    #expect(abs(seconds - furthest / 6.5 - 0.3) < 0.02, "\(seconds)")
  }

  /// The first picture after a rest can come late.
  @Test func aLongFirstPictureKeepsThePressesLight() {
    var film = Film()
    film.motion.hold(.a, roundKey: false)
    let isMoving = film.motion.advance(5, reduced: false)
    #expect(isMoving && film.motion.pose.pulses[0].map(\.age) == [0.1])
    #expect(film.posesUntilStill().count > 75, "the light still runs its way")
  }

  @Test func aSixthPressDropsTheOldestLight() {
    var film = Film()
    for count in 0..<6 {
      film.motion.hold(count.isMultiple(of: 2) ? .a : [], roundKey: false)
      film.play(0.025)
    }
    let ages = film.motion.pose.pulses[0].map { ($0.age * 40).rounded() }
    #expect(ages == [1, 2, 3, 4, 5])
  }

  /// Its edge moves as far on every iPhone, so a wide body turns less.
  @Test(arguments: [Screen.approved, .approvedSideways])
  func theBodyLeansTowardsTheKeys(screen: Screen) {
    let scene = screen.layout().scene
    let half = SIMD2<Double>(scene.bodyHalf)
    /// Right and up, in the desktop's units.
    func lean(_ keys: KeySet) -> SIMD2<Double> {
      var film = Film(motion: ControllerMotion(scene: scene))
      film.motion.hold(keys, roundKey: false)
      let poses = film.poses(1)
      expectNoJump(poses, from: Film().motion.pose)
      let end = poses[poses.count - 1]
      return SIMD2(Double(end.yaw) * half.x / 0.021 / 1.2, -Double(end.pitch) * half.y / 0.03 / 0.62)
    }
    func isClose(_ a: SIMD2<Double>, _ b: SIMD2<Double>) -> Bool { max(abs(a.x - b.x), abs(a.y - b.y)) < 1e-4 }

    #expect(isClose(lean(.right), [0.5, 0]) && isClose(lean(.left), [-0.5, 0]))
    #expect(isClose(lean(.up), [0, 0.235]) && isClose(lean(.down), [0, -0.235]))
    #expect(lean([.left, .right]) == [0, 0] && lean([]) == [0, 0])
    for key in [KeySet.a, .b, .select, .start, .r, .l] {
      let drawn = scene.keys.first { $0.key == key }?.centre ?? [9, 9]
      let place = SIMD2<Double>(drawn - scene.bodyCentre) / half * SIMD2(1.2, 0.62)
      #expect(isClose(lean(key), [place.x, min(max(place.y, -0.5), 0.5)]), "\(key) \(lean(key)) \(place)")
    }
    #expect(abs(lean([.a, .b, .r, .right]).x - 1.1) < 1e-4, "however many are held")
  }

  @Test func theBodyIsLevelWhileARealControllerIsAttached() {
    var film = Film()
    film.motion.hold([.r, .right], roundKey: false)
    film.play(1)
    #expect(film.motion.pose.yaw > 0.01 && film.motion.pose.pitch < -0.004)
    film.motion.setAttached(true)
    let poses = film.poses(1.5)
    #expect(zip(poses, poses.dropFirst()).allSatisfy { abs($1.yaw) <= abs($0.yaw) }, "it levels out as the keys sink")
    #expect(poses.last?.yaw == 0 && poses.last?.pitch == 0)
    film.motion.hold(.l, roundKey: false)
    #expect(film.poses(1.5).allSatisfy { $0.yaw == 0 && $0.pitch == 0 })
    film.motion.setAttached(false)
    #expect((film.poses(1.5).last?.yaw ?? 0) < -0.01, "L is still held")
  }

  @Test func turningThePhoneDrawsTheControllerAgain() {
    var film = Film()
    film.motion.hold(.r, roundKey: false)
    film.play(2)
    #expect(!film.isMoving)
    let before = film.motion.pose
    film.motion.scene = Screen.approvedSideways.layout().scene
    let poses = film.poses(1.5)
    expectNoJump(poses, from: before)
    #expect(poses.last?.yaw != before.yaw)
    film.motion.scene = film.motion.scene
    film.play(1.0 / 120)
    #expect(!film.isMoving, "the same place again is nothing new")
  }

  @Test(arguments: [Screen.approved, .approvedSideways]) func everythingIsSoonStill(screen: Screen) {
    var film = Film(motion: ControllerMotion(scene: screen.layout().scene))
    #expect(film.posesUntilStill().count == 2, "the first picture, and nothing after it")
    let changes: [(String, (inout ControllerMotion) -> Void)] = [
      ("press", { $0.hold([.a, .right], roundKey: false) }), ("release", { $0.hold([], roundKey: false) }),
      ("round key", { $0.hold([], roundKey: true) }), ("round key up", { $0.hold([], roundKey: false) }),
      ("attach", { $0.setAttached(true) }), ("leave", { $0.setAttached(false) }),
      (
        "cartridge out",
        {
          $0.dragCartridge(to: 0.2)
          _ = $0.dropCartridge()
        }
      ), ("cartridge in", { $0.seatCartridge() }),
    ]
    for (name, change) in changes {
      change(&film.motion)
      let start = film.motion.pose
      let poses = film.posesUntilStill()
      expectNoJump(poses, from: start)
      let seconds = Double(poses.count) / 120
      #expect(seconds > 0.1 && seconds <= 1.5, "\(name): \(seconds) s")
      let last = film.motion.pose
      film.play(0.1)
      #expect(!film.isMoving, "\(name) stays still")
      #expect(film.motion.pose.sink == last.sink && film.motion.pose.seat == last.seat)
    }
  }

  @Test func whatChangedAndStoppedBetweenTwoPicturesIsStillDrawn() {
    var film = Film()
    film.motion.dragCartridge(to: 0)
    _ = film.motion.dropCartridge()
    film.play(1.5)
    #expect(!film.isMoving && film.motion.pose.seat == 1)
    film.motion.dragCartridge(to: 1)
    _ = film.motion.dropCartridge()
    #expect(film.motion.pose.seat == 2, "all the way in, with nowhere left to go")
    film.play(1.0 / 120)
    #expect(film.isMoving)
    film.play(1)
    #expect(!film.isMoving)
  }

  @Test func aFingerRestingOnTheCartridgeCostsNothing() {
    var film = Film()
    film.motion.dragCartridge(to: 0.5)
    #expect(film.posesUntilStill().count == 2, "the picture where it stopped, and nothing after it")
    film.motion.dragCartridge(to: 0.4)
    film.play(1.0 / 120)
    #expect(film.isMoving && film.motion.pose.seat == 1.4)
  }

  @Test func theRoundKeyKeepsItsOwnFinger() {
    var film = Film()
    film.motion.hold(.a, roundKey: true)
    let pressed = film.poses(0.5)
    expectNoJump(pressed, from: Film().motion.pose)
    film.motion.hold([], roundKey: true)
    let released = film.poses(0.5)
    expectNoJump(released, from: pressed[pressed.count - 1])
    #expect(released.last?.sink[10] == 1 && released.last?.sink[0] == 0)
    film.motion.hold([], roundKey: false)
    #expect(film.poses(0.5).last?.sink[10] == 0)
  }

  @Test func holdingTheSameKeysDrawsNothingNew() {
    var film = Film()
    film.motion.hold(.a, roundKey: false)
    film.play(1.6)
    film.motion.hold(.a, roundKey: false)
    film.play(1.0 / 120)
    #expect(!film.isMoving)
  }

  @Test func turningRoundHalfwayKeepsItsSpeed() {
    var film = Film()
    film.motion.setAttached(true)
    film.play(0.08)
    let before = film.motion.pose.present
    film.play(1.0 / 120)
    let turn = film.motion.pose.present
    film.motion.setAttached(false)
    let after = film.poses(1.5).map(\.present)
    #expect(turn < 0.9 && turn > 0.1)
    // It goes on falling a little before it comes back, and no step is bigger than the last one.
    let speed = before - turn
    #expect(after[0] < turn)
    #expect(abs((turn - after[0]) - speed) < speed * 0.35)
    #expect(after.last == 1)
  }

  @Test func theKeysSinkAndRiseStraightUp() {
    var film = Film()
    film.motion.setAttached(true)
    let leaving = film.poses(1.5)
    #expect(leaving.last?.present == 0 && leaving.last?.lift == -0.33)
    expectNoJump(leaving, from: Film().motion.pose)
    film.motion.setAttached(false)
    let coming = film.poses(1.5)
    expectNoJump(coming, from: leaving[leaving.count - 1])
    #expect(coming.last?.present == 1 && coming.last?.lift == 0)
    #expect(coming.allSatisfy { $0.pitch == 0 && $0.yaw == 0 && $0.dockDip == 0 }, "no tip, and no knock on the dock")
    #expect(coming.allSatisfy { (0...1).contains($0.present) })
    // Land passes the end by 1.6% and Settle by less than .1%.
    let highest = coming.map(\.lift).max() ?? 0
    #expect(highest > 0.004 && highest < 0.007, "\(highest)")
    #expect((leaving.map(\.lift).min() ?? 0) > -0.3304)
  }

  @Test func theKeysTurnRoundHalfwayWithoutAJump() {
    var film = Film()
    var last = film.motion.pose
    for isAttached in [true, false, true, false] {
      film.motion.setAttached(isAttached)
      let poses = film.poses(0.08)
      expectNoJump(poses, from: last)
      last = poses[poses.count - 1]
    }
    film.motion.setAttached(true)
    #expect(film.poses(1.0 / 120)[0].lift > last.lift, "still on its way up")
  }

  @Test func anAxisKeepsItsPlaceAndSpeedOnAnotherSpring() {
    var axis = Axis(0, .settle)
    axis.target = 1
    axis.step(0.05, reduced: false)
    let (value, velocity) = (axis.value, axis.velocity)
    axis.move(to: 0, on: .land)
    #expect(axis.value == value && axis.velocity == velocity && axis.target == 0)
    var land = SpringState(value: value, velocity: velocity)
    _ = land.step(to: 0, .land, dt: 0.05, reduced: false)
    axis.step(0.05, reduced: false)
    #expect(axis.value == land.value && axis.velocity == land.velocity)
  }

  /// It knocks as hard from anywhere, but not when it was hardly out.
  @Test(arguments: [(0.61, 1), (0.7, 1), (0.84, 1), (0.86, 0), (1, 0)])
  func aSeatingCartridgeKnocksTheDockOnce(depth: Double, times: Int) {
    var film = Film()
    film.motion.dragCartridge(to: depth)
    film.play(0.2)
    #expect(film.motion.pose.seat == Float(1 + depth), "it stays in the hand")
    let hand = film.motion.pose
    #expect(film.motion.dropCartridge() == true)
    let poses = film.poses(1.5)
    expectNoJump(poses, from: hand)
    #expect(knocks(poses) == times)
    if times == 1 { #expect(abs(deepest(poses) - 0.0239) < 0.0003, "\(deepest(poses))") }
    let first = poses.firstIndex { $0.dockDip != 0 } ?? 0
    #expect(times == 0 || abs(poses[first].seat - 2) < 0.05, "only once it is in")
    #expect(poses.last?.seat == 2 && poses.last?.dockDip == 0)
  }

  @Test func theDockIsKnockedAgainNextTimeOnly() {
    var film = Film()
    film.motion.dragCartridge(to: 0)
    #expect(film.motion.dropCartridge() == false)
    #expect(knocks(film.poses(1.5)) == 0, "going out is quiet")
    for _ in 0..<2 {
      film.motion.seatCartridge()
      let start = film.poses(0.1)
      film.motion.seatCartridge()
      #expect(knocks(start + film.poses(1.4)) == 1, "asked twice, it still knocks once")
      film.motion.seatCartridge()
      #expect(knocks(film.poses(1.5)) == 0, "it was in already")
      film.motion.dragCartridge(to: 0.1)
      _ = film.motion.dropCartridge()
      film.play(1.5)
    }
  }

  @Test func aTapNudgesASeatedCartridgeAndPressesInOneThatIsOut() {
    var film = Film()
    #expect(film.motion.tapCartridge() == false)
    let nudged = film.poses(1.5)
    #expect(knocks(nudged) == 1)
    // .8 against a seating's 1.5.
    #expect(abs(deepest(nudged) - 0.0127) < 0.0003, "\(deepest(nudged))")
    #expect(nudged.allSatisfy { $0.seat == 2 })
    film.motion.dragCartridge(to: 0)
    _ = film.motion.dropCartridge()
    film.play(1.5)
    #expect(film.motion.tapCartridge() == true)
    let pressed = film.poses(1.5)
    #expect(pressed.last?.seat == 2)
    #expect(knocks(pressed) == 1 && abs(deepest(pressed) - 0.0239) < 0.0003)
  }

  /// A call or leaving the app ends the pull without anyone letting go.
  @Test(arguments: [(false, 0.1, 1), (false, 0.7, 1), (false, 0.9, 0), (true, 0.1, 0), (true, 0.7, 0), (true, 1, 0)])
  func anInterruptedPullPutsTheCartridgeBackWhereItWas(wasOut: Bool, depth: Double, times: Int) {
    var film = Film()
    if wasOut {
      film.motion.dragCartridge(to: 0)
      _ = film.motion.dropCartridge()
      film.play(1.5)
    }
    let before = film.motion.pose.seat
    for part in 1...5 {
      film.motion.dragCartridge(to: depth * Double(part) / 5 + (wasOut ? 0 : 1 - Double(part) / 5))
      film.play(1.0 / 120)
    }
    let hand = film.motion.pose
    film.motion.cancelDrag()
    let poses = film.poses(1.5)
    expectNoJump(poses, from: hand)
    #expect(poses.last?.seat == before)
    #expect(knocks(poses) == times)
    film.motion.cancelDrag()
    film.play(1.0 / 120)
    #expect(!film.isMoving, "with nothing in the hand there is nothing to put back")
  }

  @Test func lettingGoOfNothingMovesNothing() {
    var film = Film()
    #expect(film.motion.dropCartridge() == true, "it is in")
    film.motion.dragCartridge(to: 0)
    #expect(film.motion.dropCartridge() == false)
    film.motion.seatCartridge()
    film.play(0.02)
    // On its way in, but not yet past 60%.
    #expect(film.motion.pose.seat < 1.6 && film.motion.dropCartridge() == true)
    #expect(film.poses(1.5).last?.seat == 2)
    #expect(film.motion.dropCartridge() == true)
    film.play(1.0 / 120)
    #expect(!film.isMoving)
  }

  private func deepest(_ poses: [ControllerPose]) -> Float { poses.map(\.dockDip).max() ?? 0 }

  /// How many times the dock starts to move from rest.
  private func knocks(_ poses: [ControllerPose]) -> Int {
    let dips = [0] + poses.map(\.dockDip)
    return zip(dips, dips.dropFirst()).filter { $0 == 0 && $1 != 0 }.count
  }

  /// `held` is where it is in the hand: at most at home, and at least as high as a finger can stretch it.
  @Test(arguments: [
    (0.61, held: 1.61, true, Float(2)), (0.59, 1.59, false, 1), (0, 1, false, 1), (1, 2, true, 2),
    (-3, -0.25, false, 1), (9, 2, true, 2),
  ])
  func aCartridgeLetGoPast60PercentSeats(depth: Double, held: Float, isSeated: Bool, end: Float) {
    var film = Film()
    film.motion.dragCartridge(to: depth)
    #expect(film.motion.pose.seat == held)
    #expect(film.motion.dropCartridge() == isSeated)
    film.play(1.5)
    #expect(film.motion.pose.seat == end)
  }

  @Test func withLessMotionOneStepReachesTheEnd() {
    var motion = ControllerMotion(scene: Screen.approved.layout().scene)
    motion.hold([.a, .right], roundKey: true)
    motion.setAttached(true)
    motion.dragCartridge(to: 0.3)
    _ = motion.dropCartridge()
    let changed = motion.advance(1.0 / 60, reduced: true)
    #expect(changed)
    let pose = motion.pose
    #expect(pose.sink == [1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1])
    #expect(pose.glow == [1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0.8])
    #expect(pose.present == 0 && pose.seat == 1)
    #expect(pose.lift == -0.33 && pose.pitch == 0 && pose.yaw == 0 && pose.dockDip == 0)
    let changedAgain = motion.advance(1.0 / 60, reduced: true)
    #expect(!changedAgain && motion.pose.sink == pose.sink)
  }

  @Test func withLessMotionEveryChangeIsDrawnOnce() {
    var motion = ControllerMotion(scene: Screen.approved.layout().scene)
    func draws(_ change: (inout ControllerMotion) -> Void) -> [Bool] {
      change(&motion)
      return (0..<3).map { _ in motion.advance(1.0 / 60, reduced: true) }
    }
    let changes: [(String, (inout ControllerMotion) -> Void)] = [
      ("first", { _ in }), ("press", { $0.hold(.a, roundKey: false) }), ("release", { $0.hold([], roundKey: false) }),
      ("round key", { $0.hold([], roundKey: true) }), ("attach", { $0.setAttached(true) }),
      ("leave", { $0.setAttached(false) }), ("drag", { $0.dragCartridge(to: 0) }), ("drop", { _ = $0.dropCartridge() }),
      ("seat", { $0.seatCartridge() }), ("turn", { $0.scene = Screen.approvedSideways.layout().scene }),
    ]
    for (name, change) in changes { #expect(draws(change) == [true, false, false], "\(name)") }
    #expect(motion.pose.seat == 2 && motion.pose.dockDip == 0, "seated without a knock")

    // Turned on halfway through a movement, it ends that too.
    motion.hold(.a, roundKey: false)
    _ = motion.advance(1.0 / 60, reduced: false)
    #expect(draws { _ in } == [true, false, false])
    #expect(motion.pose.glow[0] == 1 && motion.pose.sink[0] == 1)
  }

  @Test func withLessMotionTheBodyStillLeansAtOnce() {
    var film = Film()
    film.motion.hold([.r, .right], roundKey: false)
    var motion = film.motion
    film.play(1.5)
    _ = motion.advance(1.0 / 60, reduced: true)
    #expect(motion.pose.yaw > 0.01 && motion.pose.pitch < -0.004)
    #expect(motion.pose.yaw == film.motion.pose.yaw && motion.pose.pitch == film.motion.pose.pitch)
    motion.hold([], roundKey: false)
    _ = motion.advance(1.0 / 60, reduced: true)
    #expect(motion.pose.yaw == 0 && motion.pose.pitch == 0)
  }
}
