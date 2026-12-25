import Dispatch
import Foundation
import Synchronization

/// Writes a game's files on a queue of its own, one at a time and in the order the saves were read.
final class SaveKeeper: Sendable {
  private struct Record {
    /// The last number given to a file. One is never used twice, even if the write failed.
    var number: UInt64
    /// What the file `save` holds. Nil after a failed write, which may have changed it.
    var onDisk: Data?
    var standing: SaveFiles.Standing
    /// The save at the last look, and how many looks in a row have found one to write.
    var seen: Data?
    var looks = 0
    /// The last save that two looks agreed on.
    var agreed: Data?
    /// Whether the last write of each failed, and lost something.
    var saveFailed = false, momentFailed = false

    /// The game may be partway through saving, so wait until two looks agree. One that never settles is written anyway.
    mutating func look(at save: Data, _ files: SaveFiles) {
      let isSettled = save == seen
      seen = save
      looks = save == onDisk && standing != .unsettled ? 0 : looks + 1
      guard looks > 0, isSettled || looks >= SaveKeeper.mostLooks else { return }
      if isSettled { agreed = save }
      number += 1
      write(save, isSettled: isSettled, to: files)
    }

    /// Without its moment, a half-made save waits for the next look. After leaving there is none.
    mutating func keep(_ save: Data, isLeaving: Bool, _ files: SaveFiles) {
      let isSame = save == onDisk
      // Writing it beside its moment would make it look like one the game goes on from.
      if isSame, standing == .doubtful {
        // A newer one may have failed, but the game has gone back to this one.
        saveFailed = false
        return
      }
      let isSettled = isWhole(save)
      if isSettled || isLeaving || !momentFailed {
        write(save, isSettled: isSettled, evenAlone: isLeaving, to: files)
      }
    }

    /// Matching one look isn't enough. It may have been a frame ago.
    func isWhole(_ save: Data) -> Bool { save == agreed || save == onDisk && standing == .settled }

    /// `evenAlone` writes a half-made save even if the good one before it can't be kept.
    private mutating func write(_ save: Data, isSettled: Bool, evenAlone: Bool = false, to files: SaveFiles) {
      // Failing to write bytes that are on disk already loses nothing and changes nothing.
      saveFailed = save != onDisk
      do {
        // A doubtful save may be a whole one, and it may be the only one.
        if !isSettled, standing != .unsettled {
          do { try files.keepSaveBefore() } catch where evenAlone {}
        }
        if save != onDisk { onDisk = nil }
        try files.write(save: save, number: number)
      } catch { return }
      if isSettled { files.dropSaveBefore() }
      (onDisk, standing, saveFailed, looks) = (save, isSettled ? .settled : .unsettled, false, 0)
    }
  }

  private static let mostLooks = 5

  private let files: SaveFiles
  private let queue: DispatchQueue
  /// Only used on the queue, so nothing waits for it.
  private let record: Mutex<Record>
  private let isBusy = Atomic(false)
  private let failed = Atomic(false)

  init(files: SaveFiles, loaded: SaveFiles.Loaded, queue: DispatchQueue) {
    self.files = files
    self.queue = queue
    record = Mutex(Record(number: loaded.number, onDisk: loaded.onDisk, standing: loaded.standing))
  }

  /// Whether the last write of the save or of the moment failed.
  var isFailing: Bool { failed.load(ordering: .acquiring) }

  /// Whether this save is known to be a finished one. Waits for any write still going on.
  func isWhole(_ save: Data) -> Bool { queue.sync { record.withLock { $0.isWhole(save) } } }

  /// For the game's thread, which never waits here. During a write, the save is left for the next look.
  /// `onChange` is called when writing the save starts to fail, and when nothing is failing any more.
  func look(at core: GameCore, onChange: @escaping @Sendable () -> Void) {
    guard !isBusy.load(ordering: .acquiring), let save = core.save else { return }
    isBusy.store(true, ordering: .relaxed)
    queue.async { [self] in
      let isNews = record.withLock { record in
        let hadFailed = record.saveFailed
        record.look(at: save, files)
        failed.store(record.saveFailed || record.momentFailed, ordering: .releasing)
        return record.saveFailed != hadFailed && (record.saveFailed || !record.momentFailed)
      }
      if isNews { onChange() }
      isBusy.store(false, ordering: .releasing)
    }
  }

  /// Writes both after any write still going on, then calls `whenDone`.
  func keep(
    _ moment: Result<Moment, any Error>, save: Data?, isLeaving: Bool, whenDone: @escaping @Sendable () -> Void
  ) {
    queue.async { [self] in
      record.withLock { record in
        record.number += 1
        // The moment first. It holds the save too, so stopping in between loses nothing.
        record.momentFailed = (try? files.write(moment: moment.get(), number: record.number)) == nil
        // Without its moment too: the higher number beats an older one.
        if let save { record.keep(save, isLeaving: isLeaving, files) }
        failed.store(record.saveFailed || record.momentFailed, ordering: .releasing)
      }
      whenDone()
    }
  }

  /// Returns once nothing is being written or waiting to be.
  func finish() { queue.sync {} }
}
