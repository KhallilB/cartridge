import Dispatch
import Foundation
import Synchronization

/// Writes a game's files on a queue of its own, one at a time and in the order the saves were read.
final class SaveKeeper: Sendable {
  private struct Record {
    /// The last number given to a file. One is never used twice, even if the write failed.
    var number: UInt64
    /// The newest save known to be on disk. Nil after a failed write, which may have changed the file.
    var kept: Data?
    /// The save at the last look, and how many looks in a row have found one not on disk.
    var seen: Data?
    var looks = 0
    /// Whether the last write of each failed.
    var saveFailed = false, momentFailed = false

    mutating func write(_ save: Data, to files: SaveFiles) throws {
      (kept, saveFailed) = (nil, true)
      try files.write(save: save, number: number)
      (kept, saveFailed, looks) = (save, false, 0)
    }

    /// The game may be partway through saving, so wait until two looks agree. One that never settles is written anyway.
    mutating func isDue(_ save: Data) -> Bool {
      defer { seen = save }
      looks = save == kept ? 0 : looks + 1
      return looks > 0 && (save == seen || looks >= SaveKeeper.mostLooks)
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
    record = Mutex(Record(number: loaded.number, kept: loaded.save))
  }

  /// Whether the last write of the save or of the moment failed.
  var isFailing: Bool { failed.load(ordering: .acquiring) }

  /// For the game's thread, which never waits here. During a write, the save is left for the next look.
  /// `onChange` is called when writing the save starts to fail, and when nothing is failing any more.
  func look(at core: GameCore, onChange: @escaping @Sendable () -> Void) {
    guard !isBusy.load(ordering: .acquiring), let save = core.save else { return }
    isBusy.store(true, ordering: .relaxed)
    queue.async { [self] in
      let isNews = record.withLock { record in
        guard record.isDue(save) else { return false }
        let hadFailed = record.saveFailed
        record.number += 1
        try? record.write(save, to: files)
        failed.store(record.saveFailed || record.momentFailed, ordering: .releasing)
        return record.saveFailed != hadFailed && (record.saveFailed || !record.momentFailed)
      }
      if isNews { onChange() }
      isBusy.store(false, ordering: .releasing)
    }
  }

  /// Writes both after any write still going on, then calls `whenDone`.
  func keep(_ moment: Result<Moment, any Error>, save: Data?, whenDone: @escaping @Sendable () -> Void) {
    queue.async { [self] in
      record.withLock { record in
        record.number += 1
        // The moment first. It holds the save too, so stopping in between loses nothing.
        record.momentFailed = (try? files.write(moment: moment.get(), number: record.number)) == nil
        // Without its moment too: the higher number beats an older one.
        if let save { try? record.write(save, to: files) }
        failed.store(record.saveFailed || record.momentFailed, ordering: .releasing)
      }
      whenDone()
    }
  }

  /// Returns once nothing is being written or waiting to be.
  func finish() { queue.sync {} }
}
