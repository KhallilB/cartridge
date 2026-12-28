import Foundation
import Testing

@testable import CartridgeKit

@Suite struct PictureBoxesTests {
  private func buffer(_ value: UInt32) -> [UInt32] {
    [UInt32](repeating: value, count: PictureBoxes.bytes / MemoryLayout<UInt32>.size)
  }

  @Test func frameNumberStaysPairedWithItsSlot() {
    let boxes = PictureBoxes()
    buffer(1).withUnsafeBytes { boxes.put($0, frame: 1) }

    var first: (pixel: UInt32, frame: UInt64) = (0, 0)
    var stillFirst: (pixel: UInt32, frame: UInt64) = (0, 0)
    boxes.withNewest { pixels, frame in
      first = (pixels.load(as: UInt32.self), frame)
      for next: UInt32 in 2...4 {
        buffer(next).withUnsafeBytes { boxes.put($0, frame: UInt64(next)) }
      }
      stillFirst = (pixels.load(as: UInt32.self), frame)
    }
    #expect(first.pixel == 1 && first.frame == 1)
    #expect(stillFirst.pixel == 1 && stillFirst.frame == 1)

    var latest: (pixel: UInt32, frame: UInt64) = (0, 0)
    boxes.withNewest { pixels, frame in
      latest = (pixels.load(as: UInt32.self), frame)
    }
    #expect(latest.pixel == 4 && latest.frame == 4)
  }

  @Test func concurrentPutAndReadNeverMismatchFrameAndPixels() {
    let boxes = PictureBoxes()
    let total: UInt32 = 2_000
    let producer = Thread {
      var picture = [UInt32](repeating: 0, count: PictureBoxes.bytes / MemoryLayout<UInt32>.size)
      for frame in 1...total {
        picture[0] = frame
        picture[picture.count - 1] = frame
        picture.withUnsafeBytes { boxes.put($0, frame: UInt64(frame)) }
      }
    }
    producer.start()

    var lastFrame: UInt64 = 0
    var mismatches = 0
    var regressions = 0
    while lastFrame < UInt64(total) {
      boxes.withNewest { pixels, frame in
        if frame == 0 { return }
        if frame < lastFrame { regressions += 1 }
        let words = pixels.bindMemory(to: UInt32.self)
        if words[0] != UInt32(frame) || words[words.count - 1] != UInt32(frame) { mismatches += 1 }
        lastFrame = frame
      }
    }
    #expect(mismatches == 0)
    #expect(regressions == 0)
  }

  @Test @MainActor func sessionPublishesFrameNumberMatchingFramesPlayed() async throws {
    let folder = Folder()
    let session = try GameSession(game: Data(homebrew), files: folder.files)
    let screen = PretendScreen(session)
    var seen: UInt64 = 999
    session.withNewestPicture { _, frame in seen = frame }
    #expect(seen == 0)

    session.resume()
    try await screen.play(3)
    session.withNewestPicture { _, frame in seen = frame }
    #expect(seen == 3)

    session.speed = 4
    try await screen.play()
    session.withNewestPicture { _, frame in seen = frame }
    #expect(seen == 7)
  }
}
