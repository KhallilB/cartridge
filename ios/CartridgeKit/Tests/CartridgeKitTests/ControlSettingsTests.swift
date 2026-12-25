import CartridgeKit
import Foundation
import Testing

private func settings(_ json: String) throws -> ControlSettings {
  try JSONDecoder().decode(ControlSettings.self, from: Data(json.utf8))
}

@Suite struct ControlSettingsTests {
  @Test func aNewControllerStartsWithTheOrderPrintedOnIt() {
    let settings = ControlSettings()
    #expect(settings["Xbox One"] == .xbox)
    #expect(settings["DualSense"] == .nintendo && settings["Switch Pro Controller"] == .nintendo)
  }

  @Test func eachKindOfControllerKeepsItsOwnButtons() throws {
    var settings = ControlSettings()
    settings["Xbox One"].give(.west, to: .key(.a))
    settings["DualSense"].give(.r2, to: .key(.l))
    let again = try JSONDecoder().decode(ControlSettings.self, from: JSONEncoder().encode(settings))
    #expect(again == settings)
    #expect(again["Xbox One"].button(for: .key(.a)) == .west && again["Xbox One"].button(for: .key(.b)) == .east)
    #expect(again["DualSense"].button(for: .key(.l)) == .r2 && again["DualSense"].button(for: .key(.a)) == .east)
    #expect(again["Switch Pro Controller"] == .nintendo)
  }

  @Test func aNewerFileIsReadInPart() throws {
    let settings = try settings(
      """
      {"upright": {"size": 1.1, "height": 0.2, "tilt": 3}, "sideways": {"size": "large", "height": 0.9},
       "haptics": "strong", "theme": "light",
       "controllers": {"Xbox One": {"keys": {"a": "paddle", "b": "west"}, "deadZone": 0.5}, "DualSense": 4,
                       "Next One": {"keys": {"a": "north", "turbo": "l1"}, "rumble": true}}}
      """)
    #expect(settings.upright.size == 1.1 && settings.upright.height == 0.2)
    #expect(settings.sideways.size == 1 && settings.sideways.height == 0.9)
    #expect(settings.haptics)
    #expect(settings["Xbox One"].keys == ["a": .south, "b": .west], "its own kind's button, not another's")
    #expect(settings["Xbox One"].deadZone == 0.5)
    #expect(settings["DualSense"] == .nintendo)
    #expect(settings["Next One"].keys == ["a": .north])
  }

  @Test func whatIsMissingOrWrongGetsItsDefault() throws {
    for json in ["{}", #"{"upright": 3, "sideways": [1], "haptics": null, "controllers": "none"}"#] {
      #expect(try settings(json) == ControlSettings(), "\(json)")
    }
    #expect(try settings(#"{"haptics": false}"#).haptics == false)
  }

  @Test func sizeAndHeightOutsideTheirRangeAreBroughtInside() throws {
    let settings = try settings(#"{"upright": {"size": 9, "height": -4}, "sideways": {"size": 0, "height": 7}}"#)
    #expect(settings.upright.size == 1.2 && settings.upright.height == 0)
    #expect(settings.sideways.size == 0.85 && settings.sideways.height == 1)
  }
}

@MainActor @Suite struct ControlsKeeperTests {
  private let folder = Folder()
  private func open() -> ControlsKeeper { ControlsKeeper(folder: folder.url) }

  private func put(_ text: String) throws {
    try FileManager.default.createDirectory(at: folder.url, withIntermediateDirectories: true)
    try Data(text.utf8).write(to: folder.url.appending(path: "controls.json"))
  }

  @Test func theControlsAreAsTheyWereLeft() {
    let controls = open()
    #expect(controls.settings == ControlSettings())
    controls.settings.upright.size = 0.9
    controls.settings.sideways.height = 0.8
    controls.settings.haptics = false
    controls.settings["DualSense"].give(.west, to: .key(.a))
    controls.finish()
    #expect(open().settings == controls.settings)
    #expect(folder.names == ["controls.json"], "nothing left over from writing")
  }

  @Test func nothingIsWrittenUntilSomethingChanges() throws {
    let controls = open()
    controls.settings.haptics = true
    controls.finish()
    #expect(folder.names.isEmpty)
  }

  /// Not settings at all, cut short, or from a version that knows more.
  @Test(arguments: [
    "not settings", #"{"haptics": fal"#, "", "[1]", #"{"haptics": false, "theme": "light"}"#,
    #"{"controllers": {"Xbox One": {"keys": {"a": "paddle"}, "deadZone": 0.35}}}"#,
  ])
  func whatCantBeReadIsNeverLost(text: String) throws {
    try put(text)
    let controls = open()
    controls.finish()
    #expect(folder.names == ["controls.json"] && folder.bytes("controls.json") == Data(text.utf8))
    controls.settings.upright.size = 0.9
    controls.settings.upright.size = 1.1
    controls.finish()
    #expect(folder.names == ["controls.json", "controls.kept-1.json"], "kept once, not for each change")
    #expect(folder.bytes("controls.kept-1.json") == Data(text.utf8))
    #expect(open().settings.upright.size == 1.1)
  }

  @Test func aSecondFileThatCantBeReadIsKeptBesideTheFirst() throws {
    for text in ["one", "two"] {
      try put(text)
      let controls = open()
      controls.settings.haptics = false
      controls.finish()
    }
    #expect(folder.bytes("controls.kept-1.json") == Data("one".utf8))
    #expect(folder.bytes("controls.kept-2.json") == Data("two".utf8))
  }

  /// A folder in its place can be neither read nor replaced.
  @Test func somethingElseInItsPlaceIsKeptToo() throws {
    let place = folder.url.appending(path: "controls.json")
    try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
    try Data("inside".utf8).write(to: place.appending(path: "note"))
    let controls = open()
    controls.settings.haptics = false
    controls.finish()
    #expect(!open().settings.haptics)
    #expect(folder.bytes("controls.kept-1.json/note") == Data("inside".utf8))
  }

  @Test func changesThatCantBeWrittenAreSaidAndStillWork() async throws {
    // A file where the folder should be.
    try Data("in the way".utf8).write(to: folder.url)
    let controls = open()
    #expect(!controls.isNotKept)
    controls.settings.upright.size = 0.9
    controls.finish()
    try await waitUntil { controls.isNotKept }
    #expect(controls.settings.upright.size == 0.9)
    #expect(try Data(contentsOf: folder.url) == Data("in the way".utf8))

    try FileManager.default.removeItem(at: folder.url)
    controls.settings.haptics = false
    controls.finish()
    try await waitUntil { !controls.isNotKept }
    #expect(open().settings == controls.settings, "the earlier change too")
  }

  @Test func aChangeThatCantBeWrittenLeavesTheOldFile() async throws {
    let controls = open()
    controls.settings.upright.size = 0.9
    controls.finish()
    let before = folder.bytes("controls.json")
    let inTheWay = folder.url.appending(path: "controls.json.new/full")
    try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
    controls.settings.upright.size = 1.1
    controls.finish()
    try await waitUntil { controls.isNotKept }
    #expect(folder.bytes("controls.json") == before)
  }

  /// A test keeps both in one folder.
  @Test func theSavesBesideItAreNeverTouched() throws {
    let game = Data(repeating: 7, count: 32)
    try folder.files.write(save: Data(repeating: 1, count: 512), number: 3)
    try Data("half".utf8).write(to: folder.url.appending(path: "save.new"))
    let before = try ["save", "save.new"].map { try #require(folder.bytes($0)) }
    let controls = open()
    controls.settings.haptics = false
    controls.finish()
    #expect(["save", "save.new"].map(folder.bytes) == before)
    let kept = try folder.files.load(gameSHA256: game)
    #expect(kept.save == Data(repeating: 1, count: 512) && kept.number == 3)
    #expect(!open().settings.haptics, "nor does a save touch the controls")
  }
}
