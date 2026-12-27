import Foundation
import Testing

@testable import CartridgeKit

/// Known times go in, and the numbers a person would work out by hand come out.
@Suite struct MeterTests {
  private var counts = MeterCounts()

  /// Refreshes from 10 seconds on, and a picture of the game's next frame at each time in `shown`, in refreshes.
  private mutating func play(at hertz: Double, seconds: Double, shown: [(refresh: Int, frame: Int)] = []) {
    counts.stop()
    counts.start()
    for refresh in 0...Int(seconds * hertz) {
      counts.refreshed(at: 10 + Double(refresh) / hertz, interval: 1 / hertz)
      for picture in shown where picture.refresh == refresh {
        counts.shown(picture.frame, at: 10 + Double(refresh) / hertz)
      }
    }
  }

  private func faults() -> [Int] { [counts.side.pictures, counts.side.repeated, counts.side.skipped] }

  // MARK: From a press to its picture

  @Test mutating func aPressIsTimedToTheFirstPictureThatHasIt() {
    counts.start()
    counts.played(press: 10, frame: 5)
    counts.handed(4, at: 10.010)
    counts.handed(5, at: 10.025)
    counts.handed(6, at: 10.040)
    #expect(counts.side.presses.count == 1)
    #expect(abs(counts.side.presses.worst - 1.5) < 1e-9)
    #expect(abs(counts.side.presses.median - 1.5) < 1e-9)
  }

  @Test mutating func theMedianAndTheWorstPressAreTold() {
    counts.start()
    for (index, frames) in [1.0, 1.2, 1.4, 1.6, 4.5].enumerated() {
      let time = Double(index)
      counts.played(press: time, frame: index)
      counts.handed(index, at: time + frames / 60)
    }
    #expect(abs(counts.side.presses.median - 1.4) < 1e-9)
    #expect(abs(counts.side.presses.worst - 4.5) < 1e-9)
  }

  @Test mutating func theMedianIsNeverAboveTheWorst() {
    counts.start()
    counts.played(press: 10, frame: 1)
    counts.handed(1, at: 10 + 4.13 / 60)
    #expect(counts.side.presses.median == counts.side.presses.worst)
  }

  @Test mutating func aPressWhoseOwnFrameWasNeverDrawnEndsWithTheNextPicture() {
    counts.start()
    counts.played(press: 10, frame: 5)
    counts.handed(4, at: 10.010)
    counts.handed(7, at: 10.050)
    #expect(counts.side.presses.count == 1)
    #expect(abs(counts.side.presses.worst - 3) < 1e-9)
  }

  @Test mutating func aPressThePauseCutOffIsForgotten() {
    counts.start()
    counts.played(press: 10, frame: 5)
    counts.stop()
    counts.start()
    counts.handed(5, at: 60)
    #expect(counts.side.presses.count == 0)
  }

  @Test func aControllerThatGivesItsEventsNoTimeIsNotTimed() {
    #expect(Meter.time(ofEventAged: 0.004, at: 100) == 99.996)
    #expect(Meter.time(ofEventAged: 100, at: 100) == nil, "the pretend one says 0, as if from when the phone started")
    #expect(Meter.time(ofEventAged: nil, at: 100) == nil)
  }

  // MARK: Pictures repeated and skipped

  @Test mutating func everyPictureOnTimeIsNoFault() {
    play(at: 120, seconds: 2, shown: (0..<120).map { ($0 * 2, $0) })
    #expect(faults() == [120, 0, 0])
    counts = MeterCounts()
    play(at: 60, seconds: 2, shown: (0..<120).map { ($0, $0) })
    #expect(faults() == [120, 0, 0])
  }

  @Test mutating func aPictureThatStaysTooLongIsARepeat() {
    play(at: 60, seconds: 1, shown: [(0, 0), (1, 1), (3, 2), (4, 3)])
    #expect(faults() == [4, 1, 0])
  }

  @Test mutating func aFrameThatNeverShowsIsASkip() {
    play(at: 60, seconds: 1, shown: [(0, 0), (1, 1), (2, 3), (3, 4)])
    #expect(faults() == [4, 0, 1])
  }

  @Test mutating func aHoldUpRepeatsThenSkips() {
    play(at: 120, seconds: 1, shown: [(0, 0), (2, 1), (8, 4), (10, 5)])
    #expect(faults() == [4, 2, 2])
  }

  @Test mutating func onePictureOneRefreshLateAt120IsHalfARepeat() {
    play(at: 120, seconds: 1, shown: [(0, 0), (3, 1), (4, 2), (7, 3), (8, 4)])
    #expect(faults() == [5, 0, 0], "late, then early again")
    play(at: 120, seconds: 1, shown: [(0, 0), (3, 1), (5, 2), (8, 3)])
    #expect(faults() == [9, 1, 0], "late twice")
  }

  @Test mutating func aPictureThatStaysTheWrongTimeIsUneven() {
    // Each is owed two refreshes. Three and one by turns is ten minutes of judder, though no frame is lost.
    counts.start()
    counts.refreshed(at: 10, interval: 1 / 120)
    for frame in 0..<36_000 { counts.shown(frame, at: 10 + Double(frame * 2 + frame % 2) / 120) }
    #expect(faults() == [36_000, 0, 0])
    #expect(counts.side.uneven == 35_999)
    counts = MeterCounts()
    play(at: 120, seconds: 1, shown: [(0, 0), (2, 1), (4, 2), (7, 3), (9, 4)])
    #expect(counts.side.uneven == 1)
    counts = MeterCounts()
    play(at: 60, seconds: 1, shown: [(0, 0), (1, 1), (3, 2), (4, 4)])
    #expect(counts.side.uneven == 1, "a frame that never shows is a skip, and the pictures around it are even")
  }

  @Test mutating func picturesAheadOfTimeExcuseOnlyOneRefresh() {
    play(at: 120, seconds: 1, shown: [(0, 0), (1, 1), (2, 2), (3, 3), (4, 4), (8, 5), (12, 6)])
    #expect(faults() == [7, 1, 0])
  }

  @Test mutating func aHoldAcrossAChangeOfRateIsCounted() {
    for (before, after) in [(120.0, 60.0), (60, 120)] {
      counts = MeterCounts()
      counts.start()
      counts.refreshed(at: 10, interval: 1 / before)
      counts.shown(1, at: 10)
      counts.refreshed(at: 10.05, interval: 1 / after)
      counts.shown(7, at: 10.1)
      counts.shown(8, at: 10.1 + 1.0 / 60)
      #expect(faults() == [3, 5, 5])
      #expect(counts.side.uneven == 1)
    }
  }

  @Test mutating func aHoldThatBeganAtAnotherRateIsNotJudged() {
    counts.start()
    counts.refreshed(at: 10, interval: 1.0 / 80)
    counts.shown(1, at: 10)
    counts.refreshed(at: 10.05, interval: 1.0 / 60)
    counts.shown(7, at: 10.1)
    #expect(faults() == [2, 0, 0])
    #expect(counts.side.uneven == 0)
  }

  // MARK: The thread that draws

  /// The link asks at each of these refreshes, and has something new at those in `new`.
  private mutating func ask(at hertz: Double, _ refreshes: [Int], new: Set<Int>) -> [Int] {
    counts = MeterCounts()
    counts.start()
    counts.refreshed(at: 10, interval: 1 / hertz)
    for refresh in refreshes { counts.asked(at: 10 + Double(refresh) / hertz, isNew: new.contains(refresh)) }
    return [counts.side.asked, counts.side.empty]
  }

  @Test mutating func anAskThatFindsNothingCountsOnlyWhenAFrameWasDue() {
    #expect(ask(at: 60, [0, 1, 2, 3, 4], new: [0, 1, 3, 4]) == [5, 1])
    #expect(ask(at: 120, [0, 1, 2, 3, 4], new: [0, 2, 4]) == [5, 0], "every other one has none to find")
    #expect(ask(at: 120, [0, 1, 2, 3, 4], new: [0, 3, 4]) == [5, 1])
    #expect(ask(at: 120, [0, 3, 6], new: [0, 3, 6]) == [3, 0], "a link that asks too seldom finds something each time")
    #expect(ask(at: 80, [0, 1, 2, 3], new: [0]) == [0, 0], "no other rate is judged")
    counts.stop()
    counts.asked(at: 20, isNew: false)
    #expect(counts.side.asked == 0)
  }

  @Test mutating func theTimeAtEachRateIsTold() {
    play(at: 60, seconds: 1)
    play(at: 120, seconds: 2)
    play(at: 80, seconds: 0.5)
    #expect(zip([counts.side.at60, counts.side.at120, counts.side.otherRates], [1, 2, 0.5]).allSatisfy { abs($0 - $1) < 1e-9 })
  }

  @Test mutating func atAnyOtherRateRepeatsAreMeantToBe() {
    play(at: 80, seconds: 1, shown: [(0, 0), (1, 1), (3, 2), (4, 4)])
    #expect(faults() == [4, 0, 0])
    #expect(abs(counts.side.otherRates - 1) < 1e-9)
    #expect(abs(counts.side.seconds - 1) < 1e-9)
  }

  @Test mutating func aPictureTheScreenDroppedCountsAsNotShown() {
    counts.start()
    counts.refreshed(at: 10, interval: 1 / 60)
    counts.shown(1, at: 10)
    counts.shown(2, at: 0)
    counts.shown(3, at: 10 + 2.0 / 60)
    #expect(faults() == [2, 1, 1])
  }

  // MARK: Pauses

  @Test mutating func timeInAPauseCountsForNothing() {
    play(at: 60, seconds: 1, shown: [(0, 0), (1, 1)])
    counts.stop()
    counts.refreshed(at: 40, interval: 1 / 60)
    counts.shown(2, at: 40)
    counts.game(0.004)
    counts.controller(.moving(scale: 1), at: 40, seconds: 0.004)
    counts.start()
    counts.refreshed(at: 100, interval: 1 / 60)
    counts.shown(2, at: 100)
    counts.refreshed(at: 100.02, interval: 1 / 60)
    #expect(abs(counts.side.seconds - 1.02) < 1e-9)
    #expect(abs(counts.side.longestGap - 0.02) < 1e-9)
    #expect(faults() == [3, 0, 0])
    #expect(counts.side.game.count == 0 && counts.side.moving.count == 0)
  }

  @Test mutating func uprightAndSidewaysAreCountedApart() {
    play(at: 60, seconds: 1)
    counts.turn(isSideways: true)
    counts.refreshed(at: 20, interval: 1 / 60)
    counts.refreshed(at: 20.5, interval: 1 / 60)
    #expect(abs(counts.side.seconds - 0.5) < 1e-9, "and the turn itself is no gap")
    counts.turn(isSideways: false)
    #expect(abs(counts.side.seconds - 1) < 1e-9)
  }

  // MARK: The controller and the graphics

  @Test mutating func controllerPicturesASecondAreOnlyOfOneThatMoves() {
    counts.start()
    for index in 0...30 { counts.controller(.moving(scale: 0.5), at: 10 + Double(index) / 30, seconds: 0.002) }
    counts.controller(.resting(1, strip: 0, of: 4), at: 11.1, seconds: 0.003)
    for index in 0...30 { counts.controller(.moving(scale: 0.25), at: 50 + Double(index) / 30, seconds: 0.001) }
    #expect(abs(counts.side.movingRate - 30) < 1e-6)
    #expect(abs(counts.side.moving.worst - 2) < 1e-9)
    #expect(abs(counts.side.resting.worst - 12) < 1e-9, "a whole picture is four strips")
    counts.controller(.resting(1, scale: 0.5, strip: 0, of: 4), at: 52, seconds: 0.003)
    #expect(abs(counts.side.resting.worst - 48) < 1e-9, "and a half-size strip scales up by four")
    #expect(counts.side.scale == 0.25)
  }

  @Test mutating func theLeastAndTheMostSoundAreKept() {
    counts.start()
    for (lowest, highest) in [(480, 1000), (240, 2400), (960, 2000)] { counts.hear(dry: 0, lowest: lowest, highest: highest) }
    #expect([counts.side.lowest, counts.side.highest] == [240, 2400])
  }

  @Test mutating func aDryCountWithoutExtremaIsStillKept() {
    counts.start()
    counts.hear(dry: 1, lowest: .max, highest: -1)
    #expect(counts.side.dry == 1 && counts.side.lowest == nil && counts.side.highest == nil)
  }

  // MARK: The line

  @Test mutating func theLineSaysItAll() {
    counts.compiled("game", 0.012)
    counts.compiled("controller", 0.24)
    counts.note("heat normal, Low Power Mode off")
    counts.start()
    counts.refreshed(at: 10, interval: 1 / 60)
    counts.refreshed(at: 10.5, interval: 1 / 60)
    counts.note("heat fair, Low Power Mode off")
    counts.played(press: 10, frame: 1)
    counts.handed(1, at: 10.02)
    counts.shown(1, at: 10.03)
    counts.asked(at: 10, isNew: true)
    counts.asked(at: 10.02, isNew: false)
    counts.game(0.0003)
    counts.controller(.moving(scale: 0.5), at: 10, seconds: 0.002)
    counts.controller(.moving(scale: 0.5), at: 10.02, seconds: 0.0031)
    counts.hear(dry: 2, lowest: 480, highest: 2400)
    let line = counts.line
    #expect(!line.contains("\n"))
    #expect(
      line == "Cartridge meter. Shaders: game 12 ms, controller 240 ms. "
        + "UPRIGHT 0.5 s: press to picture 1.2 frames, worst 1.2, of 1; pictures 1, uneven 0, repeated 0, skipped 0; "
        + "asked to draw 2 times, 1 found nothing new; 60 Hz 0.5 s, 120 Hz 0.0 s, other rates 0.0 s; longest gap 500.0 ms; controller 50.0 pictures a second while moving, sound dry 2; "
        + "sound waiting 10 to 50 ms; graphics game 0.30 ms, worst 0.30; controller 2.00 ms, worst 3.10, "
        + "at 0.50 size, at rest none. SIDEWAYS not played. "
        + "0 s: heat normal, Low Power Mode off; 0 s: heat fair, Low Power Mode off.")
  }

  @Test mutating func startingToMeasureForgetsAllButTheLaunch() {
    counts.compiled("game", 0.012)
    counts.note("heat fair, Low Power Mode off")
    play(at: 60, seconds: 1)
    counts.reset()
    #expect(
      counts.line == "Cartridge meter. Shaders: game 12 ms. UPRIGHT not played. SIDEWAYS not played. "
        + "0 s: heat fair, Low Power Mode off.")
  }

  @Test mutating func theLineSaysWhenItStoppedKeepingNotes() {
    for index in 0..<19 { counts.note("heat \(index)") }
    #expect(counts.line.hasSuffix("0 s: heat 18."))
    for index in 19..<30 { counts.note("heat \(index)") }
    #expect(counts.line.hasSuffix("0 s: heat 19; later ones not kept."))
  }

  // MARK: Where the times come from

  @Test func theSpeakersThreadTellsHowMuchSoundWaited() {
    let (ring, meter) = (SoundRing(frames: 16), Meter())
    let speaker = Speaker(ring: ring)
    speaker.meter = meter
    func make(_ pairs: Int) { _ = [Int16](repeating: 1, count: pairs * 2).withUnsafeBufferPointer { ring.write($0) } }
    func take(_ pairs: Int) {
      var samples = [Int16](repeating: 0, count: pairs * 2)
      samples.withUnsafeMutableBufferPointer { speaker.fill($0) }
    }
    _ = speaker.start {}
    meter.count { $0.start() }
    take(4)
    make(12)
    take(4)
    #expect(meter.count { $0.side.lowest } == nil, "until the sound flows, an empty ring is no fault")
    make(2)
    take(4)
    make(1)
    take(4)
    take(4)
    #expect(meter.count { [$0.side.dry, $0.side.lowest, $0.side.highest] } == [1, 0, 10])

    meter.count { $0.stop() }
    make(8)
    take(4)
    take(8)
    #expect(meter.count { $0.side.dry } == 1, "a pause lets it run dry")
  }

  @Test @MainActor func aPressIsPlayedByTheNextFrameAndOldKeysAreNoPress() async throws {
    let folder = Folder()
    let session = try GameSession(game: Data(homebrew), files: folder.files)
    let (meter, screen) = (Meter(), PretendScreen(session))
    session.loop.meter = meter
    session.resume()
    try await screen.play(3)
    func press(_ keys: KeySet, at time: Double) {
      meter.timing(time) { session.input.touch(keys, at: screen.time) }
    }
    press(.a, at: 1)
    try await screen.play()
    press(.a, at: 2)
    try await screen.play()
    #expect(meter.count { $0.waiting.map(\.press) } == [1])
    #expect(meter.count { $0.waiting.map(\.frame) } == [4])
    session.input.keyboard(.b)
    try await screen.play()
    #expect(meter.count { $0.waiting.count } == 1, "a press without a time of its own isn't guessed")
  }

  @Test @MainActor func theOldestPressOfAFrameIsTimedAndNoneOutlivesAPause() async throws {
    let folder = Folder()
    let session = try GameSession(game: Data(homebrew), files: folder.files)
    let (meter, screen) = (Meter(), PretendScreen(session))
    session.loop.meter = meter
    session.resume()
    try await screen.play()
    func press(_ keys: KeySet, at time: Double) {
      meter.timing(time) { session.input.touch(keys, at: screen.time) }
    }
    press(.a, at: 1)
    press([.a, .b], at: 2)
    try await screen.play()
    #expect(meter.count { $0.waiting.map(\.press) } == [1])
    press([.a, .b, .right], at: 3)
    session.pause(.person)
    session.resume()
    try await screen.play()
    #expect(meter.count { $0.waiting.isEmpty })
  }

  @Test @MainActor func aTouchThatIsIgnoredLendsNoLaterKeyItsTime() async throws {
    let folder = Folder()
    let session = try GameSession(game: Data(homebrew), files: folder.files)
    let (meter, screen) = (Meter(), PretendScreen(session))
    session.loop.meter = meter
    session.resume()
    try await screen.play()
    meter.timing(1) {}
    session.input.keyboard(.b)
    try await screen.play()
    #expect(meter.count { $0.waiting.isEmpty })
  }

  @Test @MainActor func fastPlayIsNotMeasured() async throws {
    let folder = Folder()
    let session = try GameSession(game: Data(homebrew), files: folder.files)
    let (meter, screen) = (Meter(), PretendScreen(session))
    session.loop.meter = meter
    session.resume()
    try await screen.play()
    #expect(meter.count { $0.isPlaying })
    session.speed = 4
    try await screen.play()
    #expect(!meter.count { $0.isPlaying })
    session.speed = 1
    try await screen.play()
    #expect(meter.count { $0.isPlaying })
    session.pause(.person)
    #expect(!meter.count { $0.isPlaying })
  }

  @Test func aPressSnapshotConsumesOnlyWhenDueAndLeavesLaterPressesAlone() {
    var orders = GameLoop.Orders()
    orders.isRunning = true
    orders.pressedAt = 1

    #expect(orders.take().pressedAt == 1)
    #expect(orders.pressedAt == 1, "no refresh queued")

    orders.isRunning = false
    orders.refreshed(at: 1, interval: 1 / 60)
    #expect(orders.take().pressedAt == 1)
    #expect(orders.pressedAt == 1, "loop is stopped")

    orders.isRunning = true
    orders.refreshed(at: 1, interval: 1 / 60)
    #expect(orders.take().pressedAt == 1)
    #expect(orders.pressedAt == nil, "consumed with the due snapshot")

    orders.pressedAt = orders.pressedAt ?? 2
    #expect(orders.pressedAt == 2, "later press keeps its own time")

    orders.restore(press: 1)
    #expect(orders.pressedAt == 1, "unplayed earlier press returns on due == 0")

    orders.isRunning = false
    orders.pressedAt = nil
    orders.restore(press: 1)
    #expect(orders.pressedAt == nil, "stopped loop does not resurrect a press")
  }

  @Test @MainActor func aPressOnARefreshWithNoFrameDueWaitsForTheNextFrame() throws {
    let folder = Folder()
    let session = try GameSession(game: Data(homebrew), files: folder.files)
    let meter = Meter()
    session.loop.meter = meter
    session.resume()

    meter.timing(1) { session.input.touch(.a, at: 1.0 / 120) }
    session.loop.change { $0.refreshed(at: 1.0 / 120, interval: 1.0 / 120) }
    session.loop.step()
    #expect(session.framesPlayed == 0)
    #expect(meter.count { $0.waiting.isEmpty })

    session.loop.change { $0.refreshed(at: 2.0 / 120, interval: 1.0 / 120) }
    session.loop.step()
    #expect(session.framesPlayed == 1)
    #expect(meter.count { $0.waiting.map(\.press) } == [1])
    #expect(meter.count { $0.waiting.map(\.frame) } == [1])
  }
}
