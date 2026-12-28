import CartridgeCore
import Foundation

public enum GameCoreError: Error, Equatable, Sendable {
  case notAGame, stateRefused, saveRefused, saveMissing, noMemory
}

/// One game running, with the save rules of `src-tauri/src/emulator/mgba_ffi.rs`.
/// Make another for each game. One thread owns it.
public final class GameCore {
  private let core: OpaquePointer
  /// The last save put in. mGBA may see only the start of it until the game uses its whole save chip.
  private var installedSave = Data()

  /// `clock` is for tests with made-up games: seconds since 1970, where the game's clock starts.
  public init(game: Data, soundRate: UInt32 = 48_000, clock: Int64? = nil) throws(GameCoreError) {
    guard let core = cc_create(soundRate) else { throw .noMemory }
    self.core = core
    #if DEBUG || METER || os(macOS) || targetEnvironment(simulator)
      // Our own made-up games. mGBA knows real ones from its own table.
      if game.dropFirst(0xAC).prefix(4) == Data("CTPT".utf8) { cc_fit_save_chip_and_clock(core, "CTPT") }
      if let clock { cc_pin_clock(core, clock) }
    #endif
    let loaded = game.withUnsafeBytes { cc_load_game(core, $0.bindMemory(to: UInt8.self).baseAddress, $0.count) }
    guard loaded else { throw .notAGame }
  }

  deinit { cc_destroy(core) }

  /// Plays one frame.
  public func run(keys: KeySet) {
    cc_set_keys(core, keys.rawValue)
    cc_run_frame(core)
  }

  /// The picture: 240 × 160 pixels of red, green, blue and a solid 255. Only good inside `body`.
  public func withPixels<R>(_ body: (UnsafeRawBufferPointer) -> R) -> R {
    body(UnsafeRawBufferPointer(start: cc_pixels(core), count: 240 * 160 * 4))
  }

  /// Takes the sound made so far, left then right, and returns how many pairs it wrote.
  /// Read after every frame: once about 4,096 pairs wait, mGBA drops new sound and keeps the old.
  public func readSound(into samples: UnsafeMutableBufferPointer<Int16>) -> Int {
    cc_read_sound(core, samples.baseAddress, samples.count / 2)
  }

  /// Throws away the sound made so far.
  func dropSound() {
    withUnsafeTemporaryAllocation(of: Int16.self, capacity: 2048) { while readSound(into: $0) > 0 {} }
  }

  public func saveState() throws(GameCoreError) -> Data {
    var state = Data(count: cc_state_size(core))
    let saved = state.withUnsafeMutableBytes {
      cc_save_state(core, $0.bindMemory(to: UInt8.self).baseAddress, $0.count)
    }
    guard saved else { throw .stateRefused }
    return state
  }

  /// Goes back to `state` but keeps the newest save, so no progress is lost.
  public func loadState(_ state: Data) throws(GameCoreError) {
    let newest = save
    try restore(state)
    guard let newest else { return }
    // A state from before mGBA found the save chip makes it drop what the chip held.
    if chipContents() != newest {
      try attach(newest)
      // Attaching forgets which half of the chip was in use, so restore that again.
      try restore(state)
    }
    installedSave = newest
  }

  /// Goes on from a moment, with the save it had then: nil only if the game had none. A refused moment changes nothing.
  /// `noMemory` is not a refusal: the game may be in the moment without its save, so don't go on with it.
  public func resume(state: Data, save: Data?) throws(GameCoreError) {
    if let save, save.isEmpty { throw .saveRefused }
    // Going on without the save would blank the chip, and the player's progress with it.
    if save == nil, hasSaveChip(state) { throw .saveMissing }
    try restore(state)
    if let save {
      try attach(save)
    } else {
      cc_remove_save(core)
      installedSave = Data()
    }
    try restore(state)
  }

  /// The whole save, or nil when the game has none. Never shorter than the last one put in.
  public var save: Data? {
    let chip = chipContents()
    let whole = chip + installedSave.dropFirst(chip.count)
    return whole.isEmpty ? nil : whole
  }

  /// Puts in a save and restarts the game, which reads it as it starts.
  public func install(save: Data) throws(GameCoreError) {
    try attach(save)
    cc_reset(core)
  }

  public static var stateVersion: UInt32 { cc_state_version() }

  /// The mGBA commit this was built from, as 20 bytes.
  public static var emulatorCommit: Data {
    let digits = Array(String(cString: cc_commit()))
    return Data(stride(from: 0, to: digits.count, by: 2).compactMap { UInt8(String(digits[$0...$0 + 1]), radix: 16) })
  }

  private func attach(_ save: Data) throws(GameCoreError) {
    guard !save.isEmpty else { throw .saveRefused }
    let attached = save.withUnsafeBytes { cc_load_save(core, $0.bindMemory(to: UInt8.self).baseAddress, $0.count) }
    guard attached else { throw .noMemory }
    installedSave = save
  }

  private func restore(_ state: Data) throws(GameCoreError) {
    let restored = state.withUnsafeBytes { cc_load_state(core, $0.bindMemory(to: UInt8.self).baseAddress, $0.count) }
    guard restored else { throw .stateRefused }
  }

  private func hasSaveChip(_ state: Data) -> Bool {
    state.withUnsafeBytes { cc_state_has_save_chip($0.bindMemory(to: UInt8.self).baseAddress, $0.count) }
  }

  /// The save chip as far as mGBA has found it, or else the save put in.
  private func chipContents() -> Data {
    var contents = Data(count: cc_copy_save(core, nil, 0))
    let copied = contents.withUnsafeMutableBytes {
      cc_copy_save(core, $0.bindMemory(to: UInt8.self).baseAddress, $0.count)
    }
    // Out of memory. Stopping, as Swift's own copies do, beats keeping zeros as the player's save.
    precondition(copied == contents.count, "the save could not be copied")
    return contents
  }
}
