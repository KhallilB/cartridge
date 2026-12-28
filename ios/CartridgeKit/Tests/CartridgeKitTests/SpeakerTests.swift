@testable import CartridgeKit
import Foundation
import Testing

@Suite struct SpeakerTests {
  private let ring = SoundRing(frames: 16)
  private let speaker: Speaker

  init() { speaker = Speaker(ring: ring) }

  private func gameMakes(_ sound: [Int16]) { _ = sound.withUnsafeBufferPointer { ring.write($0) } }

  /// What the speaker plays next, over whatever was in its memory.
  private func heard(_ pairs: Int) -> [Int16] {
    var samples = [Int16](repeating: 99, count: pairs * 2)
    samples.withUnsafeMutableBufferPointer { speaker.fill($0) }
    return samples
  }

  @Test func afterAPauseNoOldSoundPlays() {
    #expect(speaker.start {})
    #expect(heard(1) == [0, 0])
    gameMakes([1, 1, 2, 2, 3, 3])
    #expect(heard(1) == [1, 1])
    #expect(speaker.start {}, "the pause is over")
    #expect(heard(2) == [0, 0, 0, 0], "what waited through the pause is gone")
    gameMakes([7, 7])
    #expect(heard(1) == [7, 7], "new sound plays, and only the old was dropped")
  }

  @Test func soundThatFailedToStartIsOldToo() {
    struct Busy: Error {}
    gameMakes([1, 1])
    #expect(!speaker.start { throw Busy() }, "a call has the sound")
    #expect(heard(1) == [0, 0])
  }

  @Test func soundThatRunsOutIsSilenceAndCountedOnce() {
    _ = speaker.start {}
    #expect(heard(1) == [0, 0])
    #expect(speaker.timesDry == 0, "nothing was playing yet")
    gameMakes([5, 5, 6, 6, 7, 7])
    #expect(heard(2) == [5, 5, 6, 6])
    #expect(heard(2) == [7, 7, 0, 0])
    #expect(heard(1) == [0, 0])
    #expect(speaker.timesDry == 1)
    #expect(speaker.helpings == 1)
  }

  @Test func aMidPlaySpeakerRestartResetsTheSoundMaker() throws {
    let ring = SoundRing(frames: SoundMaker.ringSize)
    let speaker = Speaker(ring: ring)
    var maker = SoundMaker(ring: ring)
    let core = try GameCore(game: Data(tone))
    let target = Int(2.5 * 48_000 / FramePacer.hardwareRate)
    let pad = [Int16](repeating: 0, count: target * 2)
    func resetToTarget() {
      var out = [Int16](repeating: 0, count: ring.capacity * 2)
      out.withUnsafeMutableBufferPointer { speaker.fill($0) }
      _ = pad.withUnsafeBufferPointer { ring.write($0) }
    }
    #expect(speaker.start {})
    maker.startAgain()
    for _ in 0..<120 {
      core.run(keys: [])
      maker.take(from: core, isHeard: true, gameRate: FramePacer.hardwareRate)
    }
    resetToTarget()
    core.run(keys: [])
    maker.take(from: core, isHeard: true, gameRate: FramePacer.hardwareRate)
    let saturated = ring.filled

    #expect(speaker.start {})
    resetToTarget()
    core.run(keys: [])
    maker.take(from: core, isHeard: true, gameRate: FramePacer.hardwareRate)
    #expect(ring.filled > saturated)
  }
}
