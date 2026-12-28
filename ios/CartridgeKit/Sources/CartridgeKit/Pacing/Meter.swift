#if DEBUG || METER
  import Foundation
  import Synchronization
  import os

  /// Counts how playing feels, on whichever thread sees it. An ordinary release has none of this.
  /// The speaker's thread never waits for the lock.
  public final class Meter: Sendable {
    /// Every measuring build has one, and a debug build only when it is asked for.
    public static let shared: Meter? = {
      #if !METER
        guard CommandLine.arguments.contains("-measure") else { return nil }
      #endif
      let meter = Meter()
      meter.watchThePhone()
      return meter
    }()

    private let counts = Mutex(MeterCounts())
    private let isPlaying = Atomic(false)
    private let dry = Atomic(0), lowest = Atomic(Int.max), highest = Atomic(-1)

    init() {}

    @discardableResult public func count<R: Sendable>(_ body: (inout MeterCounts) -> R) -> R {
      counts.withLock { counts in
        let (dry, lowest) = (dry.exchange(0, ordering: .relaxed), lowest.exchange(.max, ordering: .relaxed))
        counts.hear(dry: dry, lowest: lowest, highest: highest.exchange(-1, ordering: .relaxed))
        defer { isPlaying.store(counts.isPlaying, ordering: .relaxed) }
        return body(&counts)
      }
    }

    /// The speaker took some of the sound that waited. Pairs at 48,000 a second.
    func heard(from before: Int, to after: Int, isDry: Bool) {
      guard isPlaying.load(ordering: .relaxed) else { return }
      if isDry { dry.add(1, ordering: .relaxed) }
      highest.max(before, ordering: .relaxed)
      lowest.min(after, ordering: .relaxed)
    }

    /// What `act` presses was pressed at `time`, which is nil when nobody knows. Nothing after it gets that time.
    public func timing(_ time: Double?, _ act: () -> Void) {
      count { $0.event = time }
      act()
      count { $0.event = nil }
    }

    /// Some controllers give no time, which makes the event look as old as the phone's last start.
    static func time(ofEventAged age: Double?, at time: Double) -> Double? { age.flatMap { $0 < 1 ? time - $0 : nil } }

    /// The time of the event behind `after`, if it pressed a key.
    func press(from before: InputMixer?, to after: InputMixer) -> Double? {
      guard var before, let time = count({ exchange(&$0.event, with: nil) }) else { return nil }
      var after = after
      return after.keys(at: time).isSubset(of: before.keys(at: time)) ? nil : time
    }

    public func save(in folder: URL) {
      try? Data((count(\.line) + "\n").utf8).write(to: folder.appending(path: "how-playing-feels.txt"))
    }

    private func watchThePhone() {
      let note: @Sendable (Notification?) -> Void = { [self] _ in
        let phone = ProcessInfo.processInfo
        let heat = [.nominal: "normal", .fair: "fair", .serious: "serious"][phone.thermalState] ?? "critical"
        count { $0.note("heat \(heat), Low Power Mode \(phone.isLowPowerModeEnabled ? "on" : "off")") }
      }
      note(nil)
      for change in [ProcessInfo.thermalStateDidChangeNotification, .NSProcessInfoPowerStateDidChange] {
        _ = NotificationCenter.default.addObserver(forName: change, object: nil, queue: nil, using: note)
      }
    }
  }

  /// What the meter has counted, in a fixed size. Times are seconds on the screen's clock, and are handed in.
  public struct MeterCounts: Sendable {
    /// How often each value came, in steps rounded up.
    struct Tally: Sendable {
      let step: Double
      private(set) var count = 0, worst = 0.0
      private(set) var steps = [Int](repeating: 0, count: 400)

      mutating func add(_ value: Double) {
        steps[min(max(Int((value / step - 1e-6).rounded(.up)), 0), steps.count - 1)] += 1
        (count, worst) = (count + 1, max(worst, value))
      }

      var median: Double {
        var left = (count + 1) / 2
        return min(worst, Double(steps.firstIndex { left -= $0; return left <= 0 } ?? 0) * step)
      }
    }

    /// One way of holding the phone. Presses are in frames of 1/60 second, and the graphics in milliseconds.
    struct Side: Sendable {
      var seconds = 0.0, at60 = 0.0, at120 = 0.0, otherRates = 0.0, longestGap = 0.0
      var presses = Tally(step: 0.1)
      var game = Tally(step: 0.05), moving = Tally(step: 0.05), resting = Tally(step: 0.05)
      var pictures = 0, uneven = 0, repeated = 0, skipped = 0
      /// How often the drawing link asked, and how often a frame was due and there was none.
      var asked = 0, empty = 0
      var movingPictures = 0, movingSeconds = 0.0, scale = 1.0
      var dry = 0
      var lowest, highest: Int?
      var movingRate: Double { movingSeconds > 0 ? Double(movingPictures) / movingSeconds : 0 }
    }

    private static let signs = OSSignposter(subsystem: "dev.cartridge.phone", category: .pointsOfInterest)

    private var sides = [Side(), Side()]
    private var isSideways = false
    private var shaders: [String] = []
    private var notes: [(seconds: Double, words: String)] = []
    private(set) var isPlaying = false
    /// When iOS says the event it now tells of happened.
    var event: Double?
    /// Played, but not on the screen yet.
    private(set) var waiting: [(press: Double, frame: Int)] = []
    private var lastRefresh, lastMoving: Double?
    private var refresh = (interval: 0.0, perFrame: Double?.none)
    private var lastPicture: (frame: Int, time: Double)?
    private var lastNew: Double?
    /// Frames that pictures stayed too long and that no repeat has counted.
    private var late = 0.0

    private(set) var side: Side {
      get { sides[isSideways ? 1 : 0] }
      _modify { yield &sides[isSideways ? 1 : 0] }
    }

    /// Asked at every refresh that isn't fast play, so only the first after a stop counts.
    mutating func start() {
      guard !isPlaying else { return }
      isPlaying = true
      (waiting, lastRefresh, lastMoving, lastPicture, lastNew, late) = ([], nil, nil, nil, nil, 0)
    }

    mutating func stop() { isPlaying = false }

    public mutating func turn(isSideways: Bool) {
      guard isSideways != self.isSideways else { return }
      self.isSideways = isSideways
      if exchange(&isPlaying, with: false) { start() }
    }

    /// The launch happened once, and the phone is as warm as it was.
    public mutating func reset() {
      sides = [Side(), Side()]
      notes = notes.suffix(1).map { (0, $0.words) }
    }

    public var seconds: Double { sides.map(\.seconds).reduce(0, +) }

    /// The game was told of a refresh of the screen.
    public mutating func refreshed(at time: Double, interval: Double) {
      guard isPlaying else { return }
      let perFrame = FramePacer.refreshesPerFrame(interval)
      if (perFrame == nil) != (refresh.perFrame == nil) { (lastPicture, lastNew, late) = (nil, nil, 0) }
      refresh = (interval, perFrame)
      if let lastRefresh {
        let gap = time - lastRefresh
        (side.seconds, side.longestGap) = (side.seconds + gap, max(side.longestGap, gap))
        switch perFrame {
        case 1: side.at60 += gap
        case 2: side.at120 += gap
        default: side.otherRates += gap
        }
      }
      lastRefresh = time
    }

    /// `frame` is the first the game played with this press.
    mutating func played(press: Double, frame: Int) {
      if waiting.count < 8 { waiting.append((press, frame)) }
    }

    /// The picture of `frame` was given to the screen, which shows it at one of its next refreshes.
    public mutating func handed(_ frame: Int, at time: Double) {
      guard isPlaying else { return }
      while let next = waiting.first, next.frame <= frame {
        waiting.removeFirst()
        let frames = (time - next.press) * 60
        side.presses.add(frames)
        Self.signs.emitEvent("Press to picture", "\(frames) frames")
      }
    }

    /// The picture of `frame` came on the glass, or never did if `time` is 0. At 60 and 120 Hz the game runs at 60, so
    /// each frame is due for one or two refreshes: any other number is uneven. At other rates nothing counts.
    public mutating func shown(_ frame: Int, at time: Double) {
      guard isPlaying, time > 0, frame != lastPicture?.frame else { return }
      side.pictures += 1
      if let last = lastPicture, frame > last.frame, let perFrame = refresh.perFrame {
        let stayed = ((time - last.time) / refresh.interval).rounded() / perFrame
        if stayed != 1 { side.uneven += 1 }
        late = max(-1 / perFrame, late + stayed - 1)
        let (repeats, skips) = (Int(max(0, late)), frame - last.frame - 1)
        late -= Double(repeats)
        (side.repeated, side.skipped) = (side.repeated + repeats, side.skipped + skips)
        if repeats + skips > 0 { Self.signs.emitEvent("Repeated or skipped", "\(repeats) and \(skips)") }
      }
      lastPicture = (frame, time)
    }

    /// The drawing link asked for a picture for the refresh at `time`. At 120 Hz every other time none is due.
    public mutating func asked(at time: Double, isNew: Bool) {
      guard isPlaying, let perFrame = refresh.perFrame else { return }
      side.asked += 1
      if isNew {
        lastNew = time
      } else if let lastNew, ((time - lastNew) / refresh.interval).rounded() >= perFrame {
        side.empty += 1
      }
    }

    public mutating func game(_ seconds: Double) {
      if isPlaying { side.game.add(seconds * 1000) }
    }

    /// The graphics chip drew the controller, in a picture that was given to the screen at `time`.
    public mutating func controller(_ step: ControllerRenderer.Step, at time: Double, seconds: Double) {
      guard isPlaying else { return }
      let before = exchange(&lastMoving, with: nil)
      switch step {
      case .moving(let scale):
        side.moving.add(seconds * 1000)
        side.scale = min(side.scale, scale)
        if let before { (side.movingPictures, side.movingSeconds) = (side.movingPictures + 1, side.movingSeconds + time - before) }
        lastMoving = time
      case .resting(_, let scale, _, let strips):
        side.resting.add(seconds * 1000 * Double(strips) / (scale * scale))
      case .fresh: break
      }
    }

    mutating func hear(dry: Int, lowest: Int, highest: Int) {
      side.dry += dry
      if lowest < .max { side.lowest = min(side.lowest ?? lowest, lowest) }
      if highest >= 0 { side.highest = max(side.highest ?? highest, highest) }
    }

    public mutating func compiled(_ name: String, _ seconds: Double) {
      shaders.append("\(name) \(Self.text(seconds * 1000, 0)) ms")
    }

    mutating func note(_ words: String) {
      if notes.count < 20 { notes.append((seconds, words)) }
    }

    private static func text(_ number: Double, _ places: Int) -> String { String(format: "%.\(places)f", number) }

    public var line: String {
      "Cartridge meter. Shaders: \(shaders.joined(separator: ", ")). UPRIGHT \(Self.words(sides[0])). "
        + "SIDEWAYS \(Self.words(sides[1])). "
        + notes.map { "\(Self.text($0.seconds, 0)) s: \($0.words)" }.joined(separator: "; ")
        + (notes.count == 20 ? "; later ones not kept." : ".")
    }

    private static func words(_ side: Side) -> String {
      guard side.seconds > 0 else { return "not played" }
      func tally(_ tally: Tally, _ unit: String, _ places: Int) -> String {
        guard tally.count > 0 else { return "none" }
        return "\(text(tally.median, places)) \(unit), worst \(text(tally.worst, places))"
      }
      let sound = [side.lowest, side.highest].map { text(Double($0 ?? 0) / 48, 0) }
      return [
        "\(text(side.seconds, 1)) s: press to picture \(tally(side.presses, "frames", 1)), of \(side.presses.count)",
        "pictures \(side.pictures), uneven \(side.uneven), repeated \(side.repeated), skipped \(side.skipped)",
        "asked to draw \(side.asked) times, \(side.empty) found nothing new",
        "60 Hz \(text(side.at60, 1)) s, 120 Hz \(text(side.at120, 1)) s, other rates \(text(side.otherRates, 1)) s",
        "longest gap \(text(side.longestGap * 1000, 1)) ms",
        "controller \(text(side.movingRate, 1)) pictures a second while moving, sound dry \(side.dry)",
        "sound waiting \(sound[0]) to \(sound[1]) ms", "graphics game \(tally(side.game, "ms", 2))",
        "controller \(tally(side.moving, "ms", 2)), at \(text(side.scale, 2)) size, at rest \(tally(side.resting, "ms", 2))",
      ].joined(separator: "; ")
    }
  }
#endif
