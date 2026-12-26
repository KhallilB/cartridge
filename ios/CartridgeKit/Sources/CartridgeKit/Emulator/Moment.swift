import Foundation

public enum MomentError: Error, Equatable, Sendable {
  case notAMoment, truncated, tooLarge, otherGame, otherEmulator
}

/// A game stopped mid-step, as bytes the desktop writes the same way in `src-tauri/src/emulator/moment.rs`.
public struct Moment: Equatable, Sendable {
  public static let maxSaveBytes = 256 * 1024
  public static let maxStateBytes = 1024 * 1024
  private static let magic = Data("CRTMOMT1".utf8)

  /// 32 bytes.
  public var gameSHA256: Data
  /// 20 bytes.
  public var mgbaCommit: Data
  public var stateVersion: UInt32
  /// Empty when the game has no save.
  public var save: Data
  public var state: Data

  /// The two hashes must have the sizes above.
  public init(gameSHA256: Data, mgbaCommit: Data, stateVersion: UInt32, save: Data, state: Data) {
    self.gameSHA256 = gameSHA256
    self.mgbaCommit = mgbaCommit
    self.stateVersion = stateVersion
    self.save = save
    self.state = state
  }

  public init(bytes: Data) throws(MomentError) {
    guard bytes.starts(with: Self.magic) else { throw .notAMoment }
    var rest = bytes.dropFirst(Self.magic.count)
    gameSHA256 = try Self.take(32, from: &rest)
    mgbaCommit = try Self.take(20, from: &rest)
    stateVersion = try Self.takeNumber(from: &rest)
    let saveLength = Int(try Self.takeNumber(from: &rest))
    let stateLength = Int(try Self.takeNumber(from: &rest))
    guard saveLength <= Self.maxSaveBytes, stateLength <= Self.maxStateBytes else { throw .tooLarge }
    guard rest.count >= saveLength + stateLength else { throw .truncated }
    guard stateLength > 0, rest.count == saveLength + stateLength else { throw .notAMoment }
    save = try Self.take(saveLength, from: &rest)
    state = try Self.take(stateLength, from: &rest)
  }

  public var bytes: Data {
    precondition(gameSHA256.count == 32 && mgbaCommit.count == 20, "the header has a fixed size")
    var bytes = Self.magic + gameSHA256 + mgbaCommit
    for number in [stateVersion, UInt32(save.count), UInt32(state.count)] {
      withUnsafeBytes(of: number.littleEndian) { bytes.append(contentsOf: $0) }
    }
    return bytes + save + state
  }

  /// Throws unless this app's emulator can go on from here with the game that has this SHA-256.
  public func check(game sha256: Data) throws(MomentError) {
    guard gameSHA256 == sha256 else { throw .otherGame }
    guard mgbaCommit == GameCore.emulatorCommit, stateVersion == GameCore.stateVersion else { throw .otherEmulator }
  }

  /// A copy, so it doesn't keep the whole file in memory.
  private static func take(_ count: Int, from rest: inout Data) throws(MomentError) -> Data {
    guard rest.count >= count else { throw .truncated }
    defer { rest = rest.dropFirst(count) }
    return Data(rest.prefix(count))
  }

  private static func takeNumber(from rest: inout Data) throws(MomentError) -> UInt32 {
    try take(4, from: &rest).reversed().reduce(0) { $0 << 8 | UInt32($1) }
  }
}

extension GameCore {
  /// Goes on from a moment that `check(game:)` accepted. An empty save means the game had none.
  public func resume(_ moment: Moment) throws(GameCoreError) {
    try resume(state: moment.state, save: moment.save.isEmpty ? nil : moment.save)
  }
}
