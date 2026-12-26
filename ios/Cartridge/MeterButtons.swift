#if DEBUG || METER
  import CartridgeKit
  import SwiftUI

  /// On the paused screen of a measuring build.
  struct MeterButtons: View {
    @State private var seconds = 0.0

    var body: some View {
      if let meter = Meter.shared {
        HStack {
          Button("Start measuring") {
            meter.count { $0.reset() }
            seconds = 0
          }
          Button("Copy \(Int(seconds)) s") { UIPasteboard.general.string = meter.count(\.line) }
        }
        .buttonStyle(.bordered).controlSize(.large)
        .onAppear { seconds = meter.count(\.seconds) }
      }
    }
  }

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
