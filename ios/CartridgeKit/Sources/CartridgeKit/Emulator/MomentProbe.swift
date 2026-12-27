import CryptoKit
import Foundation

// moment-probe needs this on a Mac and in the simulator, even in a release build. An app on a phone doesn't.
#if DEBUG || METER || os(macOS) || targetEnvironment(simulator)
  /// Plays made-up games and moments the same way as src-tauri/examples/moment_probe.rs, so the two can be compared.
  public enum MomentProbe {
    /// 1 January 2026, so the game's clock is the same in every run.
    private static let clock: Int64 = 1_767_225_600

    /// Plays one frame and adds its sound to `sound`.
    private static func playFrame(_ core: GameCore, _ frame: Int, _ sound: inout SHA256) {
      core.run(keys: frame % 7 == 0 ? .a : [])
      let samples = withUnsafeTemporaryAllocation(of: Int16.self, capacity: 4096) { samples in
        let pairs = core.readSound(into: samples)
        return Data(buffer: UnsafeBufferPointer(rebasing: samples[..<(pairs * 2)]))
      }
      sound.update(data: samples)
    }

    /// The game's moment after 120 frames, as bytes.
    public static func write(_ game: Data) throws -> Data {
      let core = try GameCore(game: game, clock: clock)
      var sound = SHA256()
      for frame in 0..<120 { playFrame(core, frame, &sound) }
      let moment = Moment(
        gameSHA256: Data(SHA256.hash(data: game)), mgbaCommit: GameCore.emulatorCommit,
        stateVersion: GameCore.stateVersion, save: core.save ?? Data(), state: try core.saveState())
      return moment.bytes
    }

    /// Plays 60 frames on from the moment. A line for each of the pictures, state, save and sound.
    public static func play(_ game: Data, _ file: Data) throws -> String {
      let moment = try Moment(bytes: file)
      try moment.check(game: Data(SHA256.hash(data: game)))
      let core = try GameCore(game: game, clock: clock)
      try core.resume(moment)

      var (pictures, sound) = (SHA256(), SHA256())
      for frame in 120..<180 {
        playFrame(core, frame, &sound)
        core.withPixels { pictures.update(bufferPointer: $0) }
      }
      let hashes = [
        ("pictures", pictures.finalize()), ("state", SHA256.hash(data: try core.saveState())),
        ("save", SHA256.hash(data: core.save ?? Data())), ("sound", sound.finalize()),
      ]
      return hashes.map { name, hash in "\(name) \(hash.map { String(format: "%02x", $0) }.joined())\n" }.joined()
    }

    /// Plays the moment in `folder` and leaves the answer there. An old one goes first, so it can't pass for a new one.
    public static func leaveAnswer(in folder: URL, _ play: (URL) -> String = answer) -> String {
      let place = folder.appending(path: "answer")
      do {
        if FileManager.default.fileExists(atPath: place.path) { try FileManager.default.removeItem(at: place) }
        let answer = play(folder)
        try Data(answer.utf8).write(to: place, options: .atomic)
        return answer
      } catch {
        return "not saved\n\(error)\n"
      }
    }

    /// Whether `moment` plays on as `played` says a Mac did, and this phone's own hashes.
    public static func answer(in folder: URL) -> String {
      func file(_ name: String) throws -> Data { try Data(contentsOf: folder.appending(path: name)) }
      do {
        let played = try play(file("game"), file("moment"))
        return try (Data(played.utf8) == file("played") ? "same\n" : "different\n") + played
      } catch {
        return "different\n\(error)\n"
      }
    }
  }
#endif
