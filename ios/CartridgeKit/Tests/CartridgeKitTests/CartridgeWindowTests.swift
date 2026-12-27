@testable import CartridgeKit
import Foundation
import Testing

@MainActor @Suite struct CartridgeWindowTests {
  private let folder = Folder()

  @Test func theWindowShowsWhereTheGameWasLeft() async throws {
    let first = PretendScreen(try GameSession(game: Data(homebrew), files: folder.files))
    #expect(first.session.window == nil, "a game never played has no picture yet")
    first.session.resume()
    first.session.input.touch(.a, at: 0)
    try await first.play(20)
    first.session.leaveForeground()
    let again = PretendScreen(try GameSession(game: Data(homebrew), files: folder.files))
    #expect(again.session.window?.pixels.prefix(3) == Data([0, 255, 0]))
    #expect(again.colour == [0, 255, 0], "the screen still gets it too")
  }
}
