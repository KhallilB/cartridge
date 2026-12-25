import CartridgeKit
import Foundation
import Testing

private let saveLengthAt = 64
private let stateLengthAt = 68

/// The desktop's tests read the same file.
private func exampleFile() throws -> Data {
  try Data(contentsOf: repository.appending(path: "fixtures/shared/moment.bin"))
}

private var example: Moment {
  Moment(
    gameSHA256: Data(0..<32), mgbaCommit: Data(0xA0..<0xB4), stateVersion: 7,
    save: Data("a made-up save".utf8), state: Data("a made-up state, not a real one".utf8))
}

private func exampleFile(length: UInt32, at place: Int) throws -> Data {
  var file = try exampleFile()
  file.replaceSubrange(place..<place + 4, with: withUnsafeBytes(of: length.littleEndian) { Data($0) })
  return file
}

@Suite struct MomentTests {
  @Test func theSharedExampleReadsAndWritesBackUnchanged() throws {
    let file = try exampleFile()
    #expect(try Moment(bytes: file) == example)
    #expect(example.bytes == file)
    let fromTheMiddle = try Moment(bytes: (Data([1, 2, 3]) + file).dropFirst(3))
    #expect(fromTheMiddle == example)
    #expect(fromTheMiddle.state.startIndex == 0, "a copy, not a view of the file")
  }

  @Test func theLargestMomentAndOneWithoutASaveComeBackWhole() throws {
    var largest = example
    largest.save = Data(repeating: 0x5A, count: 256 * 1024)
    largest.state = Data(repeating: 0xA5, count: 1024 * 1024)
    var withoutASave = example
    withoutASave.save = Data()
    for moment in [largest, withoutASave] {
      let isWhole = try Moment(bytes: moment.bytes) == moment
      #expect(isWhole)
    }
  }

  @Test func aMomentCutShortAnywhereIsRefused() throws {
    let file = try exampleFile()
    for length in 0..<file.count {
      #expect(throws: length < 8 ? MomentError.notAMoment : .truncated, "\(length) bytes") {
        try Moment(bytes: file.prefix(length))
      }
    }
  }

  @Test func missingBytesAreNoticedBeforeAnEmptyState() throws {
    let file = try exampleFile(length: 0, at: stateLengthAt).prefix(80)
    #expect(throws: MomentError.truncated) { try Moment(bytes: file) }
  }

  @Test(arguments: [
    (saveLengthAt, 300 * 1024), (saveLengthAt, 256 * 1024 + 1), (saveLengthAt, .max),
    (stateLengthAt, 1024 * 1024 + 1), (stateLengthAt, .max),
  ] as [(Int, UInt32)])
  func aSizeOverTheLimitIsRefusedThoughItsBytesAreMissing(place: Int, length: UInt32) throws {
    let file = try exampleFile(length: length, at: place)
    #expect(throws: MomentError.tooLarge) { try Moment(bytes: file) }
  }

  @Test func otherFilesAreNotMoments() throws {
    let file = try exampleFile()
    var noState = example
    noState.state = Data()
    var newer = file
    newer[7] = UInt8(ascii: "2")
    for bytes in [file + [0], noState.bytes, newer, Data(count: 500)] {
      #expect(throws: MomentError.notAMoment) { try Moment(bytes: bytes) }
    }
  }

  @Test func aMomentOnlyFitsItsOwnGameAndEmulator() throws {
    var ours = example
    ours.mgbaCommit = GameCore.emulatorCommit
    ours.stateVersion = GameCore.stateVersion
    let (game, otherGame) = (example.gameSHA256, Data(repeating: 9, count: 32))
    try ours.check(game: game)
    #expect(throws: MomentError.otherGame) { try ours.check(game: otherGame) }
    #expect(throws: MomentError.otherGame, "the game comes first") { try example.check(game: otherGame) }

    var otherCommit = ours
    otherCommit.mgbaCommit[19] ^= 1
    var otherVersion = ours
    otherVersion.stateVersion += 1
    for moment in [otherCommit, otherVersion] {
      #expect(throws: MomentError.otherEmulator) { try moment.check(game: game) }
    }
  }

  @Test(arguments: [batteryGame, homebrew])
  func aRunningGameGoesOnFromItsMomentsBytes(game: [UInt8]) throws {
    let first = try GameCore(game: Data(game))
    for _ in 0..<20 { first.run(keys: .a) }
    let moment = Moment(
      gameSHA256: example.gameSHA256, mgbaCommit: GameCore.emulatorCommit, stateVersion: GameCore.stateVersion,
      save: first.save ?? Data(), state: try first.saveState())
    let received = try Moment(bytes: moment.bytes)
    try received.check(game: example.gameSHA256)

    let second = try GameCore(game: Data(game))
    try second.resume(received)
    for core in [first, second] {
      for _ in 0..<30 { core.run(keys: []) }
    }
    let isTheSame = try first.saveState() == second.saveState() && first.save == second.save
    #expect(isTheSame)
  }
}
