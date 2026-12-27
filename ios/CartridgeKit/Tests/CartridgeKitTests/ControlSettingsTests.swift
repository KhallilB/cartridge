import CartridgeKit
import Foundation
import Synchronization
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

  @Test func whatIsSetIsBroughtInsideToo() {
    for way in [\ControlSettings.upright, \.sideways] {
      var settings = ControlSettings()
      for (value, size, height) in [(9, 1.2, 1), (-4, 0.85, 0), (.nan, 1, 0.5), (.infinity, 1.2, 1), (0.9, 0.9, 0.9)] {
        (settings[keyPath: way].size, settings[keyPath: way].height) = (value, value)
        #expect(settings[keyPath: way].size == size && settings[keyPath: way].height == height, "\(value)")
      }
    }
  }

  /// No number here can be that large.
  @Test func aHugeNumberIsAWrongOne() throws {
    let settings = try settings(
      """
      {"upright": {"size": 1e999, "height": 0.2}, "sideways": {"size": 1.1, "height": -1e999},
       "controllers": {"DualSense": {"keys": {"a": "west"}, "deadZone": 1e999}}}
      """)
    #expect(settings.upright.size == 1 && settings.upright.height == 0.2)
    #expect(settings.sideways.size == 1.1 && settings.sideways.height == 0.5)
    #expect(settings["DualSense"].keys == ["a": .west] && settings["DualSense"].deadZone == 0.35)
  }

  /// A job whose button can't be read gets its default back, if nothing else has it.
  @Test func aWrongTypeAmongGoodButtonsLosesOnlyThatOne() throws {
    let settings = try settings(
      """
      {"controllers": {
        "DualSense": {"keys": {"a": "west", "b": 5, "l": null}, "actions": {"fast": ["r2"], "tray": "l1"}, "deadZone": "wide"},
        "Xbox One": {"keys": 3, "deadZone": 0.5}}}
      """)
    let pad = settings["DualSense"]
    #expect(pad.keys == ["a": .west, "b": .south], "L's default does the tray now")
    #expect(pad.actions == ["fast": .r2, "tray": .l1] && pad.deadZone == 0.35)
    let xbox = settings["Xbox One"]
    #expect(xbox.keys == ControllerMap.xbox.keys && xbox.actions == ControllerMap.xbox.actions)
  }

  @Test func anOutOfRangeDeadZoneFallsBackToDefault() throws {
    let settings = try settings(#"{"controllers": {"DualSense": {"deadZone": 1.5}, "Xbox One": {"deadZone": -0.2}}}"#)
    #expect(settings["DualSense"].deadZone == 0.35 && settings["Xbox One"].deadZone == 0.35)
  }
}

@MainActor @Suite struct ControlsKeeperTests {
  private let folder = Folder()
  private let queue = DispatchQueue(label: "Controls in a test")
  private func open() -> ControlsKeeper { ControlsKeeper(folder: folder.url, savesOn: queue) }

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
    #"{"upright": {"size": 1e999, "height": 0.5}}"#,
    #"{"controllers": {"Xbox One": {"keys": {"a": "paddle"}, "deadZone": 0.35}}}"#,
  ])
  func whatCantBeReadIsNeverLost(text: String) throws {
    try put(text)
    let controls = open()
    controls.finish()
    #expect(folder.names == ["controls.json"] && folder.bytes("controls.json") == Data(text.utf8))
    for size in [0.9, 1.1] {
      controls.settings.upright.size = size
      controls.finish()
    }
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

  /// Locked away at launch, as before the first unlock, and there again by the first change.
  @Test func whatCouldntBeReadAtLaunchIsKeptEvenIfItCanBeReadLater() throws {
    let text = #"{"haptics": false, "upright": {"size": 0.9}}"#
    try put(text)
    let place = folder.url.appending(path: "controls.json").path
    try #require(chmod(place, 0) == 0)
    let controls = open()
    #expect(controls.settings == ControlSettings())
    try #require(chmod(place, 0o600) == 0)
    for height in [0.8, 0.9] {
      controls.settings.sideways.height = height
      controls.finish()
    }
    #expect(folder.names == ["controls.json", "controls.kept-1.json"], "kept once")
    #expect(folder.bytes("controls.kept-1.json") == Data(text.utf8))
    #expect(open().settings.sideways.height == 0.9)
  }

  @Test func leavingTriesOnceMoreToKeepTheLastChange() async throws {
    let controls = open()
    let inTheWay = folder.url.appending(path: "controls.json.new/full")
    try FileManager.default.createDirectory(at: inTheWay, withIntermediateDirectories: true)
    controls.settings.haptics = false
    queue.sync {}
    try await waitUntil { controls.isNotKept }
    try FileManager.default.removeItem(at: inTheWay.deletingLastPathComponent())
    controls.finish()
    #expect(!open().settings.haptics)
    try await waitUntil { !controls.isNotKept }
  }

  /// Dragging a slider makes many. The disk may be busy with an earlier one.
  @Test func onlyTheNewestOfManyChangesIsWritten() throws {
    let controls = open()
    let place = folder.url.appending(path: "controls.json").path
    let written = Mutex<Set<UInt64>>([])
    queue.suspend()
    for step in 0...50 {
      controls.settings.upright.height = Double(step) / 50
      // Each write makes a new file.
      queue.async {
        let file = try? FileManager.default.attributesOfItem(atPath: place)[.systemFileNumber] as? UInt64
        written.withLock { files in if let file { files.insert(file) } }
      }
    }
    queue.resume()
    controls.finish()
    #expect(written.withLock(\.count) == 1)
    #expect(open().settings.upright.height == 1)
  }

  @Test func theLastOfManyChangesIsAlwaysTheOneKept() {
    let controls = open()
    for round in 1...20 {
      for step in 0...20 { controls.settings.sideways.height = Double((step * round) % 21) / 20 }
      if round.isMultiple(of: 3) { controls.finish() }
    }
    controls.settings.sideways.height = 0.33
    controls.finish()
    #expect(open().settings == controls.settings && open().settings.sideways.height == 0.33)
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

/// What the player is told when the settings in use are not the ones kept.
@MainActor @Suite struct UnreadControlsTests {
  private let folder = Folder()

  private func open(_ text: String?) throws -> ControlsKeeper {
    try FileManager.default.createDirectory(at: folder.url, withIntermediateDirectories: true)
    if let text { try Data(text.utf8).write(to: folder.url.appending(path: "controls.json")) }
    return ControlsKeeper(folder: folder.url)
  }

  @Test(arguments: ["", "not settings", "[1]", #"{"upright": {"size": "large"}, "next": 2}"#])
  func aFileThatGaveOnlyTheDefaultsIsSaidUntilAChangeIsKept(text: String) async throws {
    let controls = try open(text)
    #expect(controls.isNotRead)
    controls.settings.haptics = false
    controls.finish()
    try await waitUntil { !controls.isNotRead }
  }

  @Test(arguments: [nil, "{}", #"{"haptics": false, "next": 2}"#, #"{"haptics": true}"#])
  func nothingIsSaidOfAFileThatWasReadEvenInPart(text: String?) throws {
    #expect(try !open(text).isNotRead)
  }

  /// A folder where the file should be can't be read.
  @Test func aFileThatCantBeOpenedIsSaid() throws {
    try FileManager.default.createDirectory(
      at: folder.url.appending(path: "controls.json"), withIntermediateDirectories: true)
    #expect(ControlsKeeper(folder: folder.url).isNotRead)
  }
}
