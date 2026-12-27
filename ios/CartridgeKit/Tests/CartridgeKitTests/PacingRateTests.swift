import CartridgeKit
import Testing

/// A screen that misses refreshes and changes its rate, told the way a display link tells it.
@Suite struct PacingRateTests {
  private struct Refresh { var time, interval, hertz: Double }

  /// One second at each rate. One in `missed` refreshes is never told.
  private func refreshes(at rates: [Double], missed: Int) -> [Refresh] {
    var (time, count) = (100.0, 0)
    return rates.flatMap { hertz in
      (0..<Int(hertz)).compactMap { _ in
        time += 1 / hertz
        count += 1
        return count.isMultiple(of: missed) ? nil : Refresh(time: time, interval: 1 / hertz, hertz: hertz)
      }
    }
  }

  private func rate(at hertz: Double) -> Double { [60, 120].contains(hertz) ? 60 : FramePacer.hardwareRate }

  @Test(arguments: [120.0, 80, 60, 40, 30])
  func aMissedRefreshIsNotASlowerScreen(hertz: Double) {
    var pacer = FramePacer()
    var frames = 0
    for refresh in refreshes(at: [Double](repeating: hertz, count: 20), missed: 7) {
      frames += pacer.framesDue(at: refresh.time, refreshInterval: refresh.interval, speed: 1)
      #expect(pacer.gameRate == rate(at: hertz))
    }
    #expect(abs(Double(frames) - 20 * rate(at: hertz)) <= 3)
  }

  @Test func theGameKeepsItsSpeedWhenTheScreenChangesItsRate() {
    var pacer = FramePacer()
    let rates = [120.0, 60, 120, 80, 60, 40, 120, 30, 60, 24, 80, 120]
    var frames = 0
    for refresh in refreshes(at: rates, missed: 11) {
      frames += pacer.framesDue(at: refresh.time, refreshInterval: refresh.interval, speed: 1)
      #expect(pacer.gameRate == rate(at: refresh.hertz))
    }
    #expect(abs(Double(frames) - rates.map(rate).reduce(0, +)) <= 3)
  }
}
