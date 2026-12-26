import Foundation
import Testing

@testable import CartridgeKit

/// What the app answers about a game and a moment copied to the phone, beside what the Mac printed for them.
@Suite struct MomentProbeTests {
  private let folder = Folder()

  /// The Mac's three files. `spoil` changes the moment on its way.
  private func answer(_ spoil: (inout Data) -> Void = { _ in }) throws -> [String] {
    try FileManager.default.createDirectory(at: folder.url, withIntermediateDirectories: true)
    var moment = try MomentProbe.write(Data(batteryGame))
    try Data(batteryGame).write(to: folder.url.appending(path: "game"))
    try Data(MomentProbe.play(Data(batteryGame), moment).utf8).write(to: folder.url.appending(path: "played"))
    spoil(&moment)
    try moment.write(to: folder.url.appending(path: "moment"))
    return MomentProbe.answer(in: folder.url).split(separator: "\n").map(String.init)
  }

  @Test func aWholeMomentPlaysOnTheSame() throws {
    let lines = try answer()
    #expect(lines.first == "same")
    #expect(lines.dropFirst().map { $0.prefix { $0 != " " } } == ["pictures", "state", "save", "sound"])
    #expect(lines.dropFirst().allSatisfy { $0.split(separator: " ").last?.count == 64 })
  }

  @Test func oneWrongByteInTheMomentIsDifferent() throws {
    let lines = try answer { $0[$0.count - 1] ^= 1 }
    #expect(lines.first == "different" && lines.count == 5)
  }

  @Test func aMomentCutShortOrMissingIsDifferentAndSaysWhy() throws {
    let lines = try answer { $0 = $0.dropLast() }
    #expect(lines == ["different", "truncated"])
    let nothing = MomentProbe.answer(in: folder.url.appending(path: "nowhere"))
    #expect(nothing.hasPrefix("different\n") && nothing.count > 12)
  }
}
