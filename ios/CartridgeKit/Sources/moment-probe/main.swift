// Plays made-up games and moments for ios/scripts/check-moments.sh, as src-tauri/examples/moment_probe.rs does.
import CartridgeKit
import CryptoKit
import Foundation

/// 1 January 2026, so the game's clock is the same in every run.
let clock: Int64 = 1_767_225_600

/// Plays one frame and adds its sound to `sound`.
func playFrame(_ core: GameCore, _ frame: Int, _ sound: inout SHA256) {
  core.run(keys: frame % 7 == 0 ? .a : [])
  let samples = withUnsafeTemporaryAllocation(of: Int16.self, capacity: 4096) { samples in
    let pairs = core.readSound(into: samples)
    return Data(buffer: UnsafeBufferPointer(rebasing: samples[..<(pairs * 2)]))
  }
  sound.update(data: samples)
}

func write(_ game: Data, to out: URL) throws {
  let core = try GameCore(game: game, clock: clock)
  var sound = SHA256()
  for frame in 0..<120 { playFrame(core, frame, &sound) }
  let moment = Moment(
    gameSHA256: Data(SHA256.hash(data: game)), mgbaCommit: GameCore.emulatorCommit,
    stateVersion: GameCore.stateVersion, save: core.save ?? Data(), state: try core.saveState())
  try moment.bytes.write(to: out)
}

func play(_ game: Data, _ file: Data) throws {
  var moment = try Moment(bytes: file)
  try moment.check(game: Data(SHA256.hash(data: game)))
  // Proves that check-moments.sh notices one wrong byte. The last one is in the game's memory.
  if ProcessInfo.processInfo.environment["CARTRIDGE_PROBE_BREAK"] == "1" {
    moment.state[moment.state.count - 1] ^= 1
  }
  let core = try GameCore(game: game, clock: clock)
  try core.resume(moment)

  var (pictures, sound) = (SHA256(), SHA256())
  for frame in 120..<180 {
    playFrame(core, frame, &sound)
    core.withPixels { pictures.update(bufferPointer: $0) }
  }
  show("pictures", pictures.finalize())
  show("state", SHA256.hash(data: try core.saveState()))
  show("save", SHA256.hash(data: core.save ?? Data()))
  show("sound", sound.finalize())
}

func show(_ name: String, _ hash: SHA256.Digest) {
  print(name, hash.map { String(format: "%02x", $0) }.joined())
}

let words = CommandLine.arguments.dropFirst()
let files = words.dropFirst().map { URL(filePath: $0) }
switch (words.first, files.count) {
case ("write", 2): try write(Data(contentsOf: files[0]), to: files[1])
case ("play", 2): try play(Data(contentsOf: files[0]), Data(contentsOf: files[1]))
default:
  FileHandle.standardError.write(Data("usage: moment-probe write <game> <out> | play <game> <moment>\n".utf8))
  exit(2)
}
