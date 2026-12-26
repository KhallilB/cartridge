// Plays made-up games and moments for ios/scripts/check-moments.sh, as src-tauri/examples/moment_probe.rs does.
import CartridgeKit
import Foundation

let words = CommandLine.arguments.dropFirst()
let files = words.dropFirst().map { URL(filePath: $0) }
switch (words.first, files.count) {
case ("write", 2): try MomentProbe.write(Data(contentsOf: files[0])).write(to: files[1])
case ("play", 2):
  var moment = try Data(contentsOf: files[1])
  // Proves that check-moments.sh notices one wrong byte. The last one is in the game's memory.
  if ProcessInfo.processInfo.environment["CARTRIDGE_PROBE_BREAK"] == "1" { moment[moment.count - 1] ^= 1 }
  print(try MomentProbe.play(Data(contentsOf: files[0]), moment), terminator: "")
default:
  FileHandle.standardError.write(Data("usage: moment-probe write <game> <out> | play <game> <moment>\n".utf8))
  exit(2)
}
