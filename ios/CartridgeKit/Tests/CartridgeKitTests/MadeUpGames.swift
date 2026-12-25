/// A made-up game with no logo: a header, then these words from 0xC0 on.
func madeUpGame(code: String = "CHB0", _ words: [UInt32]) -> [UInt8] {
  func bytes(_ word: UInt32) -> [UInt8] { withUnsafeBytes(of: word.littleEndian, Array.init) }
  var game = bytes(0xEA00_002E) + [UInt8](repeating: 0, count: 156)
  game += Array("CARTRIDGE_HB".utf8) + Array(code.utf8) + Array("00".utf8) + [0x96]
  game += [UInt8](repeating: 0, count: 10)
  game.append(0 &- game[0xA0...0xBC].reduce(0x19, &+))
  return game + [0, 0] + words.flatMap(bytes)
}

/// The words of fixtures/homebrew/mod.rs: a red screen, green while A is held.
let homebrew = madeUpGame([
  0xE3A0_0301, 0xE3A0_1B01, 0xE381_1003, 0xE1C0_10B0, 0xE280_2E13, 0xE3A0_4406, 0xE1D2_30B0, 0xE313_0001,
  0x03A0_6E3E, 0x13A0_601F, 0xE1A0_7004, 0xE3A0_5C96, 0xE0C7_60B2, 0xE255_5001, 0x1AFF_FFFC, 0xEAFF_FFF5,
])

/// The words of `build_tone_rom` in src-tauri/src/emulator/test_rom.rs: a steady 440 Hz note.
let tone = madeUpGame([
  0xE3A0_0301, 0xE3A0_1080, 0xE1C0_18B4, 0xE3A0_1CFF, 0xE381_1077, 0xE1C0_18B0, 0xE3A0_1002, 0xE1C0_18B2,
  0xE3A0_1A0F, 0xE381_1080, 0xE1C0_16B2, 0xE3A0_1C86, 0xE381_10D6, 0xE1C0_16B4, 0xEAFF_FFFE,
])

/// Shows the first byte of its save as the screen's colour at boot, and writes 0x5A there while A is held.
/// mGBA must find the save chip itself. The program is `build_battery_rom`'s, in the same file, with a screen.
let batteryGame = madeUpGame([
  0xE3A0_040E, 0xE3A0_1402, 0xE5D0_2000, 0xE5C1_2000, 0xE3A0_3301, 0xE3A0_C405, 0xE1CC_20B0, 0xE3A0_5000,
  0xE1C3_50B0, 0xE283_3E13, 0xE3A0_405A, 0xE280_6C55, 0xE286_6055, 0xE280_7C2A, 0xE287_70AA, 0xE3A0_80AA,
  0xE3A0_9055, 0xE3A0_A0A0, 0xE28B_B001, 0xE581_B004, 0xE1D3_50B0, 0xE315_0001, 0x1AFF_FFFA, 0xE5C6_8000,
  0xE5C7_9000, 0xE5C6_A000, 0xE5C0_4000, 0xEAFF_FFF5,
])

/// A byte written to the save chip.
struct Poke {
  let address, byte: UInt32
  init(_ address: UInt32, _ byte: UInt32) { (self.address, self.byte) = (0x0E00_0000 + address, byte) }
}

/// Writes the first bytes at boot and the others once A is held, then idles.
func pokeGame(atBoot: [Poke], onA: [Poke]) -> [UInt8] {
  var words: [UInt32] = []
  var loads: [(at: Int, value: UInt32)] = []
  func load(_ register: UInt32, _ value: UInt32) {
    loads.append((words.count, value))
    words.append(0xE59F_0000 | register << 12)  // ldr r<register>, [pc, #...]
  }
  func write(_ pokes: [Poke]) {
    for poke in pokes {
      load(0, poke.address)
      load(1, poke.byte)
      words.append(0xE5C0_1000)  // strb r1, [r0]
    }
  }
  write(atBoot)
  load(0, 0x0400_0130)
  words += [0xE1D0_10B0, 0xE311_0001, 0x1AFF_FFFC]  // wait: ldrh r1, [r0]; tst r1, #1; bne wait
  write(onA)
  words.append(0xEAFF_FFFE)
  for load in loads {
    // The processor reads two words ahead of the running instruction.
    words[load.at] |= UInt32((words.count - load.at - 2) * 4)
    words.append(load.value)
  }
  return madeUpGame(words)
}
