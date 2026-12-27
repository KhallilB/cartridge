#if DEBUG || METER
  import CartridgeKit
  import Foundation

  /// With `-check-moment`, plays the moment in Documents/moment-check instead of the game, and leaves the answer there.
  @concurrent nonisolated func momentAnswer() async -> String? {
    guard CommandLine.arguments.contains("-check-moment") else { return nil }
    // The game's clock follows the time zone, and check-moments.sh plays in this one.
    setenv("TZ", "UTC", 1)
    let folder = URL.documentsDirectory.appending(path: "moment-check")
    let answer = MomentProbe.answer(in: folder)
    try? Data(answer.utf8).write(to: folder.appending(path: "answer"))
    return answer
  }
#endif
