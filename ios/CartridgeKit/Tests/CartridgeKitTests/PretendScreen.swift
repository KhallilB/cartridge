import CartridgeKit
import Testing

/// Drives a session as a 60 Hz screen would, waiting for each frame.
@MainActor final class PretendScreen {
  let session: GameSession
  private var refreshes = 0
  var time: Double { Double(refreshes) / 60 }

  init(_ session: GameSession) { self.session = session }

  func play(_ count: Int = 1) async throws {
    for _ in 0..<count {
      let before = session.framesPlayed
      refreshes += 1
      session.screenRefreshed(at: time, interval: 1 / 60)
      try await waitUntil { session.framesPlayed > before }
    }
  }

  /// Plays until the save has been looked at, which is after every 120th frame. Up to four at a time, to be quick.
  func playToTheNextLook() async throws {
    repeat {
      refreshes += min(4, 120 - session.framesPlayed % 120) - 1
      try await play()
    } while session.framesPlayed % 120 != 0
  }

  /// The screen stands still for two seconds, then goes on.
  func stall() async throws {
    refreshes += 120
    try await play()
  }

  /// A refresh that should play nothing. A second one can't overtake the first, so nothing is left running.
  func refreshPaused(_ count: Int = 20) async throws {
    let before = session.framesPlayed
    for _ in 0..<count {
      refreshes += 1
      session.screenRefreshed(at: time, interval: 1 / 60)
      try await Task.sleep(for: .milliseconds(1))
    }
    #expect(session.framesPlayed == before)
  }

  var colour: [UInt8] {
    var colour: [UInt8] = []
    session.withNewestPicture { colour = Array($0.prefix(3)) }
    return colour
  }
}

@MainActor func waitUntil(_ isDone: () -> Bool) async throws {
  // Only a broken loop gets anywhere near this.
  for _ in 0..<20_000 where !isDone() { try await Task.sleep(for: .milliseconds(1)) }
  try #require(isDone())
}

/// Whether `batteryGame` read a save starting with `byte` when it started: five bits of red, then green.
@MainActor func hasRead(_ byte: UInt8, _ screen: PretendScreen) -> Bool {
  screen.colour[0] >> 3 == byte & 31 && screen.colour[1] >> 3 == byte >> 5
}
