import CartridgeKit
import Foundation
import Testing

@Suite struct PacingFrameTests {
  /// Frames run at each refresh of a screen whose times shake by up to a fifth of a refresh.
  private func frames(hertz: Double, seconds: Double, speed: Int = 1) -> [Int] {
    var pacer = FramePacer()
    return (0..<Int(hertz * seconds)).map { refresh in
      let shake = Double(refresh * 7 % 5 - 2) * 0.1
      let time = 100 + (Double(refresh) + shake) / hertz
      return pacer.framesDue(at: time, refreshInterval: 1 / hertz, speed: speed)
    }
  }

  @Test func oneFramePerRefreshAt60AndEverySecondAt120() {
    #expect(frames(hertz: 60, seconds: 10) == [Int](repeating: 1, count: 600))
    let fast = frames(hertz: 120, seconds: 10)
    #expect(fast.reduce(0, +) == 600)
    #expect(zip(fast, fast.dropFirst()).allSatisfy { $0 + $1 == 1 })
  }

  @Test(arguments: [30.0, 24, 80, 48])
  func normalSpeedAtOtherRefreshRates(hertz: Double) {
    let total = frames(hertz: hertz, seconds: 10).reduce(0, +)
    #expect(abs(total - 597) <= 1)
  }

  @Test func theRateFollowsTheScreen() {
    var pacer = FramePacer()
    let rates = [(60.0, 60.0), (120, 60), (30, 59.7275), (59.94, 60), (80, 59.7275)]
    for (second, (hertz, rate)) in rates.enumerated() {
      _ = pacer.framesDue(at: Double(second), refreshInterval: 1 / hertz, speed: 1)
      #expect(pacer.gameRate == rate, "\(hertz) Hz")
    }
  }

  @Test func aLongStallDoesNotFastForward() {
    var pacer = FramePacer()
    _ = pacer.framesDue(at: 1, refreshInterval: 1 / 60, speed: 1)
    #expect(pacer.framesDue(at: 3, refreshInterval: 1 / 60, speed: 1) == 4)
    #expect(pacer.framesDue(at: 3 + 1.0 / 60, refreshInterval: 1 / 60, speed: 1) == 1)
  }

  @Test func speedFourRunsFourFrames() {
    #expect(frames(hertz: 60, seconds: 1, speed: 4) == [Int](repeating: 4, count: 60))
    #expect(frames(hertz: 60, seconds: 1, speed: 2) == [Int](repeating: 2, count: 60))
    #expect(frames(hertz: 24, seconds: 1, speed: 4).reduce(0, +) >= 238)
  }

  @Test func aRefreshToldTwiceRunsNothingMore() {
    var pacer = FramePacer()
    #expect(pacer.framesDue(at: 1, refreshInterval: 1 / 60, speed: 1) == 1)
    #expect(pacer.framesDue(at: 1, refreshInterval: 1 / 60, speed: 1) == 0)
    #expect(pacer.framesDue(at: 0.5, refreshInterval: 1 / 60, speed: 1) == 0)
  }
}

@Suite struct PacingSoundTests {
  /// Ten minutes of a game making sound and a speaker taking it, on clocks that disagree.
  @Test(arguments: [60.0, 120, 30, 24], [-0.003, 0, 0.003])
  func tenMinutesWithClocks03PercentApart(hertz: Double, apart: Double) {
    let (perFrame, block) = (48_000 / FramePacer.hardwareRate, 512.0)
    let (target, size) = (Int(2.5 * perFrame), Int(8 * perFrame))
    var pacer = FramePacer()
    var control = RateControl(target: target)
    var filled = Double(target)
    var made = 0.0
    var nextBlock = 0.0
    for refresh in 0..<Int(600 * hertz) {
      let now = Double(refresh) / hertz
      while nextBlock <= now {
        #expect(now < 1 || filled >= block, "empty at \(now) s")
        filled = max(0, filled - block)
        nextBlock += block / (48_000 * (1 + apart))
      }
      for _ in 0..<pacer.framesDue(at: now, refreshInterval: 1 / hertz, speed: 1) {
        made += perFrame / (pacer.gameRate / FramePacer.hardwareRate * control.adjustment(filled: Int(filled)))
        filled += made.rounded(.down)
        made -= made.rounded(.down)
      }
      #expect(now < 1 || Int(filled) < size, "full at \(now) s")
    }
    #expect(abs(filled - Double(target)) < 3 * perFrame, "the ring ends near its target")
  }

  @Test func adjustmentNeverPassesHalfAPercent() {
    for filled in [0, 100_000] {
      var control = RateControl(target: 2000)
      let all = (0..<1000).map { _ in control.adjustment(filled: filled) }
      #expect(all.allSatisfy { (0.995...1.005).contains($0) })
      #expect(all.last == (filled == 0 ? 0.995 : 1.005))
    }
  }

  @Test func resampledSineKeepsPitchAndLevel() {
    let ratio = 1.0046
    let count = 96_000
    let turn = 2 * Double.pi * 440 / 48_000
    let input = (0..<count).flatMap { index -> [Int16] in
      let value = Int16((10_000 * sin(turn * Double(index))).rounded())
      return [value, -value]
    }
    var resampler = Resampler()
    var output: [Int16] = []
    var room = [Int16](repeating: 0, count: 2048)
    // Odd sizes, so a wrong join between blocks shows.
    var start = 0
    while start < count {
      let pairs = min([1, 803, 2, 797, 5][start % 5], count - start)
      let made = input[start * 2..<(start + pairs) * 2].withUnsafeBufferPointer { block in
        room.withUnsafeMutableBufferPointer { resampler.process(block, ratio: ratio, into: $0) }
      }
      output += room[..<(made * 2)]
      start += pairs
    }
    let left = stride(from: 0, to: output.count, by: 2).map { Double(output[$0]) }
    let right = stride(from: 1, to: output.count, by: 2).map { Double(output[$0]) }
    #expect(abs(left.count - Int(Double(count) / ratio)) <= 1)
    #expect(zip(left, right).allSatisfy { abs($0 + $1) <= 1 })

    // Where the wave crosses zero going up, once it is steady.
    var crossings: [Double] = []
    for index in 4801..<left.count where left[index - 1] < 0 && left[index] >= 0 {
      let rise = left[index] - left[index - 1]
      crossings.append(Double(index) - left[index] / rise)
    }
    let length = crossings[crossings.count - 1] - crossings[0]
    let pitch = Double(crossings.count - 1) / length * 48_000
    #expect(abs(pitch - 440 * ratio) < 0.1)
    var power = 0.0
    for value in left[4800...] { power += value * value }
    let level = (power / Double(left.count - 4800)).squareRoot()
    #expect(abs(20 * log10(level / (10_000 / 2.0.squareRoot()))) < 0.1)
    // The curve is smooth: no step is larger than the wave's own steepest.
    let steepest = zip(left, left.dropFirst()).map { abs($1 - $0) }.max() ?? 0
    #expect(steepest < 10_000 * turn * ratio * 1.02)
  }

  @Test func aFullRingRefusesTheRestAndAnEmptyOneGivesNothing() {
    let ring = SoundRing(frames: 4)
    var out = [Int16](repeating: 9, count: 12)
    let six: [Int16] = Array(1...12)
    #expect(six.withUnsafeBufferPointer(ring.write) == 4)
    #expect(ring.filled == 4)
    #expect(six.withUnsafeBufferPointer(ring.write) == 0)
    #expect(out.withUnsafeMutableBufferPointer { ring.read(into: .init(rebasing: $0[..<6])) } == 3)
    #expect(out[..<6] == [1, 2, 3, 4, 5, 6])
    #expect(six.withUnsafeBufferPointer(ring.write) == 3)
    #expect(out.withUnsafeMutableBufferPointer { ring.read(into: $0) } == 4)
    #expect(out[..<8] == [7, 8, 1, 2, 3, 4, 5, 6])
    #expect(out.withUnsafeMutableBufferPointer { ring.read(into: $0) } == 0)
    _ = six.withUnsafeBufferPointer(ring.write)
    ring.empty()
    #expect(ring.filled == 0)
  }

  @Test func ringLosesNothingAcrossTwoThreads() async {
    let ring = SoundRing(frames: 1000)
    let total = 1_000_000
    let writer = Thread {
      var next = 0
      var block = [Int16](repeating: 0, count: 2 * 77)
      while next < total {
        let pairs = min(77, total - next)
        for pair in 0..<pairs {
          block[pair * 2] = Int16(truncatingIfNeeded: next + pair)
          block[pair * 2 + 1] = Int16(truncatingIfNeeded: (next + pair) >> 16)
        }
        next += block.withUnsafeBufferPointer { ring.write(.init(rebasing: $0[..<(pairs * 2)])) }
      }
    }
    writer.start()
    var (seen, wrong) = (0, 0)
    var block = [Int16](repeating: 0, count: 2 * 101)
    while seen < total {
      let pairs = block.withUnsafeMutableBufferPointer { ring.read(into: $0) }
      for pair in 0..<pairs {
        let value = Int(UInt16(bitPattern: block[pair * 2])) | Int(block[pair * 2 + 1]) << 16
        if value != seen + pair { wrong += 1 }
      }
      seen += pairs
    }
    #expect(wrong == 0)
    #expect(ring.filled == 0)
  }
}
