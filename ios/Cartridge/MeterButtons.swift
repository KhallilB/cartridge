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
#endif
