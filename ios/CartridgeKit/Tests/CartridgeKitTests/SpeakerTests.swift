import CartridgeKit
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
}
