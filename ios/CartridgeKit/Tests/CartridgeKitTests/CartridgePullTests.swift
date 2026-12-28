@testable import CartridgeKit
import CoreGraphics
import Foundation
import Testing

/// Random numbers that are the same each time, so a failure can be seen again. The method is SplitMix64.
private struct Dice: RandomNumberGenerator {
  private var state: UInt64

  init(seed: UInt64) { state = seed }

  mutating func next() -> UInt64 {
    state &+= 0x9E37_79B9_7F4A_7C15
    var number = state
    number = (number ^ number >> 30) &* 0xBF58_476D_1CE4_E5B9
    number = (number ^ number >> 27) &* 0x94D0_49BB_1331_11EB
    return number ^ number >> 31
  }
}

@MainActor @Suite struct CartridgePullTests {
  /// Points the cartridge rises in one lift.
  private let points: CGFloat = 13.6

  // MARK: The finger

  @Test func aFingerIsATapForItsFirstFivePoints() {
    var pull = CartridgePull(at: 400, lift: 0, points: points)
    for y in [400, 395.1, 404.9, 398] as [CGFloat] {
      let height = pull.move(to: y)
      #expect(height == nil)
    }
    #expect(!pull.isMoved)
    let first = pull.move(to: 395), next = pull.move(to: 399)
    #expect(first != nil && pull.isMoved)
    #expect(next != nil, "from then on every point counts")
  }

  /// The first lift takes 2.2 times the finger's way, the second as much as it rises, and then it stretches.
  @Test(arguments: [
    (0, 0), (14.96, 0.5), (29.92, 1), (36.72, 1.5), (43.52, 2), (50.32, 2.158), (57.12, 2.216), (900, 2.25),
  ])
  func theCartridgeFollowsTheFinger(up: CGFloat, lift: Double) throws {
    var pull = CartridgePull(at: 400, lift: 0, points: points)
    _ = pull.move(to: 300)
    let height = pull.move(to: 400 - up)
    #expect(abs(try #require(height) - lift) < 0.001, "\(height ?? -1)")
  }

  @Test func itNeverGoesBelowItsDock() {
    var pull = CartridgePull(at: 400, lift: 0, points: points)
    let height = pull.move(to: 700)
    #expect(height == 0)
  }

  @Test(arguments: [0, 0.3, 1, 1.4, 2]) func takingHoldHalfwayMovesNothing(lift: Double) throws {
    var pull = CartridgePull(at: 400, lift: lift, points: points)
    _ = pull.move(to: 380)
    let height = pull.move(to: 400)
    #expect(abs(try #require(height) - lift) < 0.001, "\(height ?? -1)")
  }

  @Test func onTheRubberBandItIsTakenFromTheTop() throws {
    var pull = CartridgePull(at: 400, lift: 2.2, points: points)
    _ = pull.move(to: 380)
    let height = pull.move(to: 400)
    #expect(abs(try #require(height) - 2) < 0.001)
  }

  // MARK: Letting go

  @Test(arguments: [(0.0, false), (0.39, false), (0.4, false), (0.41, true), (1, true), (2.25, true)])
  func aShortPullSpringsBackAndALongOneStaysOut(lift: Double, isOut: Bool) {
    for start in [false, true] {
      var seat = CartridgeSeat()
      if start { [.drag(lift: 1), .drop].forEach { seat.take($0) } }
      #expect(seat.isOut == start)
      seat.take(.drag(lift: lift))
      #expect(abs(seat.lift - lift) < 0.001)
      seat.take(.drop)
      #expect(seat.isOut == isOut)
    }
  }

  @Test func aCallPutsItBackWhereItWas() {
    var seat = CartridgeSeat()
    [.drag(lift: 2), .cancel].forEach { seat.take($0) }
    #expect(!seat.isOut)
    [.drag(lift: 2), .drop, .drag(lift: 0), .cancel].forEach { seat.take($0) }
    #expect(seat.isOut)
    seat.take(.cancel)
    #expect(seat.isOut, "nothing was in the hand")
  }

  @Test func onlyPressingItInOrATapBringsItHome() {
    for move in [.tap, .pressIn] as [CartridgeMove] {
      var seat = CartridgeSeat()
      seat.take(move)
      #expect(!seat.isOut)
      [.drag(lift: 1), .drop].forEach { seat.take($0) }
      seat.take(move)
      #expect(!seat.isOut)
    }
  }

  // MARK: How it is drawn

  private func frames(isCalm: Bool = false) -> ControllerFrames {
    let screen = Screen.tall
    return ControllerFrames(
      .init(
        layout: screen.layout(), size: screen.size, ratio: 1, scheme: Scheme.all[0], isAttached: false, isCalm: isCalm))
  }

  /// Every place it is drawn in, and whether it was home by then.
  private func play(
    _ frames: inout ControllerFrames, from time: Double
  ) -> [(seat: Float, dip: CGFloat, isHome: Bool)] {
    var drawn: [(Float, CGFloat, Bool)] = []
    for count in 1...120 {
      guard let (picture, _) = frames.next(at: time + Double(count) / 60), let dock = picture.dock else { continue }
      drawn.append((dock.seat, dock.dip, frames.cartridge.isHome))
    }
    return drawn
  }

  @Test func itIsHomeOnceItHasArrivedAndNotWhenItIsLetGo() throws {
    var frames = frames()
    #expect(frames.cartridge.isHome)
    frames.move(.drag(lift: 1.8))
    #expect(!frames.cartridge.isHome)
    frames.move(.drop)
    let out = play(&frames, from: 0)
    #expect(out.last?.seat == 1 && out.allSatisfy { !$0.isHome && $0.dip == 0 })
    frames.move(.tap)
    #expect(!frames.cartridge.isHome, "on its way")
    let home = play(&frames, from: 10)
    #expect(home.allSatisfy { $0.isHome == ($0.seat >= 1.98) || $0.isHome && $0.dip != 0 })
    #expect(home.last?.isHome == true && home.last?.seat == 2)
    #expect(home.contains { $0.dip != 0 }, "it knocks on the dock")
  }

  @Test func withLessMotionItIsThereAtOnceButFollowsTheFinger() {
    var frames = frames(isCalm: true)
    for lift in [0.5, 1.5, 2.25] {
      frames.move(.drag(lift: lift))
      let drawn = play(&frames, from: lift * 10)
      #expect(drawn.first?.seat == Float(2 - lift) && drawn.last?.seat == Float(2 - lift))
    }
    frames.move(.drop)
    #expect(play(&frames, from: 40).first?.seat == 1)
    frames.move(.pressIn)
    let home = play(&frames, from: 50)
    frames.move(.pullOut)
    #expect(play(&frames, from: 60).first?.seat == 1)
    #expect(home.first?.seat == 2 && home.first?.isHome == true)
  }

  /// The app decides with a cartridge of its own, which nobody plays. The drawn one must always agree.
  @Test func theDrawnOneAlwaysAgreesWithTheOneThatDecides() {
    var random = Dice(seed: 17)
    var (frames, seat) = (frames(), CartridgeSeat())
    var moves: [CartridgeMove] = []
    for step in 0..<400 {
      let move: CartridgeMove =
        switch Int.random(in: 0..<9, using: &random) {
        case 0...3: .drag(lift: Double.random(in: 0...2.25, using: &random))
        case 4, 5: .drop
        case 6: .cancel
        case 7: .pullOut
        default: Bool.random(using: &random) ? .tap : .pressIn
        }
      moves.append(move)
      frames.move(move)
      seat.take(move)
      seat.settle()
      for count in 0..<Int.random(in: 0..<20, using: &random) { _ = frames.next(at: Double(step) + Double(count) / 60) }
      #expect(frames.cartridge.isOut == seat.isOut, "after \(moves.suffix(6))")
    }
  }

  @Test func aPictureMadeWhileItIsOutShowsItOut() throws {
    var seat = CartridgeSeat()
    [.drag(lift: 1.5), .drop].forEach { seat.take($0) }
    seat.settle()
    var frames = frames()
    frames.cartridge = seat
    let next = frames.next(at: 1)
    #expect(try #require(next).picture.dock?.seat == 1)
  }

  // MARK: Where a finger finds it

  @Test(arguments: Screen.every) func itsAreasAreLargeEnoughAndCoverNoKey(screen: Screen) {
    for scale in [0.85, 1, 1.2] {
      for lift in [0, 0.5, 1] {
        let layout = screen.layout(scale: scale, lift: lift)
        for area in [layout.cartridge, layout.attachedCartridge] {
          #expect(area.width >= 43.999 && area.height >= 43.999, "\(area)")
          #expect(CGRect(origin: .zero, size: screen.size).contains(area), "\(area)")
        }
        let (dock, moved) = (layout.dockFrame, layout.attachedDockFrame)
        #expect(layout.cartridge.minX <= dock.midX - 96 * dock.width / 260 && layout.cartridge.midX == dock.midX)
        #expect(layout.attachedCartridge.midX == moved.midX && layout.attachedCartridge.minY < moved.midY)
        #expect(abs(layout.liftPoints(isAttached: false) - 17 * dock.width / 260) < 0.001)
        #expect(abs(layout.liftPoints(isAttached: true) - 17 * moved.width / 260) < 0.001)
        for key in layout.keys.map(\.touch) + [layout.roundKey] {
          #expect(key.intersection(layout.cartridge).isNull || key.intersection(layout.cartridge).height < 0.01)
        }
        #expect(!layout.attachedCartridge.intersects(layout.attachedRoundKey), "\(screen)")
      }
    }
  }

  // MARK: The game while it is out

  @Test func nothingPlaysOnWhileTheCartridgeIsOut() throws {
    let folder = Folder()
    let session = try GameSession(game: Data(homebrew), files: folder.files)
    session.resume()
    session.input.touch(.a, at: 1)
    session.pause(.out)
    #expect(session.state == .paused(.out))
    #expect(session.input.keys(at: 1).isEmpty, "every key is let go")
    session.resume()
    #expect(session.state == .paused(.out))
    session.pause(.tray)
    session.leaveForeground()
    #expect(session.state == .paused(.out))
    session.putBack()
    #expect(session.state == .paused(.person), "back in its dock, and still paused")
    session.resume()
    #expect(session.state == .playing)
  }

  @Test func pullingItOutOfAPausedGameSaysSo() throws {
    let folder = Folder()
    let session = try GameSession(game: Data(homebrew), files: folder.files)
    session.resume()
    session.putBack()
    #expect(session.state == .playing, "it wasn't out")
    session.pause(.controllerLeft)
    session.pause(.out)
    #expect(session.state == .paused(.out))
  }
}
