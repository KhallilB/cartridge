import Synchronization

/// Hands finished pictures from the game's thread to the drawing thread. Neither ever waits.
/// Each side keeps one box, and swaps it with the box in the middle.
final class PictureBoxes: @unchecked Sendable {
  static let bytes = 240 * 160 * 4
  private static let isNew = 4

  private let boxes: UnsafeMutableRawBufferPointer
  /// Only the game's thread uses this one, and only the drawing thread the next.
  private var writing = 0
  private var showing = 1
  /// The middle box, with `isNew` added until it has been taken.
  private let middle = Atomic(2)

  init() {
    boxes = .allocate(byteCount: 3 * Self.bytes, alignment: 16)
    boxes.initializeMemory(as: UInt8.self, repeating: 0)
  }

  deinit { boxes.deallocate() }

  func put(_ picture: UnsafeRawBufferPointer) {
    box(writing).copyMemory(from: UnsafeRawBufferPointer(rebasing: picture.prefix(Self.bytes)))
    writing = middle.exchange(writing | Self.isNew, ordering: .acquiringAndReleasing) & 3
  }

  func withNewest(_ body: (UnsafeRawBufferPointer) -> Void) {
    if middle.load(ordering: .relaxed) & Self.isNew != 0 {
      showing = middle.exchange(showing, ordering: .acquiringAndReleasing) & 3
    }
    body(UnsafeRawBufferPointer(box(showing)))
  }

  private func box(_ index: Int) -> UnsafeMutableRawBufferPointer {
    UnsafeMutableRawBufferPointer(rebasing: boxes[index * Self.bytes..<(index + 1) * Self.bytes])
  }
}
