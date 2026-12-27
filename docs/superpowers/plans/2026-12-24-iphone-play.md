# iPhone App, Steps 1 and 2: Prove It and Play It

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Prove a running game can move between the desktop's emulator and the iPhone's, then play a made-up game on the iPhone app with finished on-screen controls, plug-in controllers, sound and motion.

**Architecture:** mGBA and a small C layer are built into one XCFramework with iPhone, simulator and Mac slices. A local Swift package, `ios/CartridgeKit`, holds everything that isn't a screen, so its tests run on the Mac in seconds. A thin SwiftUI and Metal app, `ios/Cartridge.xcodeproj`, draws it. Nothing here connects to the desktop app yet.

**Tech Stack:** Swift 6, SwiftUI, Metal, AVAudioEngine, GameController, Core Haptics, Swift Testing, XCUITest, CMake, C11, Rust.

**Spec:** `docs/superpowers/specs/2026-12-24-iphone-companion-design.md`, with ADR-0018. Facts already checked are in `docs/superpowers/plans/2026-12-24-iphone-play-discovery.md`, called **Found** below; each task names the parts it needs. Steps 3 to 7 of the spec (connect, carry, judge, leave home, finish) each get their own plan, written once the step before it works.

## Global Constraints

- No third-party Swift packages. No retail ROM, save or art anywhere, including screenshots.
- iOS deployment target 26.0, one build setting, lowered if Khallil's iPhone needs it. iPhone only. Dark theme only.
- Signing team is never committed. It comes from the untracked `ios/Signing.local.xcconfig` (`DEVELOPMENT_TEAM = …`).
- `ios/build/` is generated and git-ignored. Never commit an XCFramework or a `.gba`.
- Key bits: A 0, B 1, Select 2, Start 3, Right 4, Left 5, Up 6, Down 7, R 8, L 9. Active high.
- Movement uses only the four springs. Nothing moves while idle. With Reduce Motion, values jump to their end.
- Touch areas are at least 44 points and never overlap.
- The audio thread never waits, locks or allocates.
- People see "game", never "ROM". No console maker's name or logo in the app.
- Comments: one line inline, three lines at most for a doc comment.
- Rust: no non-test `.unwrap()` or `.expect()` outside `emulator/`, and every check under "Verification" in `AGENTS.md` passes.
- Conventional Commits, `git commit -S`, no AI attribution. One task is one pull request, under 400 production lines. Split at a commit boundary if it grows past that.
- Branches are cut from a freshly fetched `origin/main`, with `git submodule update --init --recursive` run first.
- Both apps set mGBA's volume to `0x100`. Tests that read the clock pin it and set `TZ=UTC`.
- Shaders are text files in `CartridgeKit`, compiled when the app starts. Never add a `.metal` file.
- One `xcodebuild` at a time.
- Tests never pass or fail on how fast this machine is. Time is a number handed in.
- Tests live in their own files, not inline, so the review's line count is right.
- Read `docs/review-guidelines.md`, the nearest `AGENTS.md` and the parts of Found your task names before editing.

## Review Focus

1. **Two thumbs on one key, or a thumb leaving the D-pad:** the key stays down until the last finger leaves, and the D-pad keeps following its own finger. (Task 10)
2. **A controller unplugged while a button is held:** nothing stays pressed, and the game pauses. (Task 12)
3. **A call or Control Centre while a key is held:** keys are released, and the save and moment are on disk before the app is in the background. (Task 13)
4. **Low Power Mode or a hot phone dropping the screen to 30 Hz:** the game and its sound keep normal speed. (Task 11)
5. **A damaged moment or save file at launch:** it is set aside, the game starts, and the app says what happened. (Task 13)

## File map

| Path | Responsibility |
| --- | --- |
| `third_party/mgba-build.txt` | The pinned mGBA commit and every CMake flag. Read by the Rust and iPhone builds |
| `src-tauri/src/emulator/moment.rs` | A moment as bytes, with what it needs to load |
| `src-tauri/examples/moment_probe.rs` | Writes made-up games and checks moments for the cross-emulator proof |
| `fixtures/play_test/` | A made-up game that answers all ten keys |
| `fixtures/shared/*.json` | Springs, schemes, keys and controller defaults, read by TypeScript, Rust and Swift tests |
| `ios/CoreShim/cartridge_core.{h,c}` | The only C interface Swift sees |
| `ios/scripts/build-core.sh`, `check-moments.sh` | Build the XCFramework; run the proof |
| `ios/CartridgeKit/Sources/CartridgeKit/Emulator/` | `GameCore`, `KeySet`, `Moment`, `GameSession`, `GameLoop`, `PictureBoxes`, `SaveFiles`, `SaveKeeper` |
| `…/Input/` | `ControllerLayout`, `TouchTracker`, `ControllerMap`, `InputMixer`, `ControllerWatcher` |
| `…/Pacing/` | `FramePacer`, `SoundRing`, `RateControl`, `Resampler` |
| `…/Motion/` | `Spring`, `Axis`, `ControllerMotion` |
| `…/Look/` | `Scheme`, the renderers, and their shaders as `….metal.txt` |
| `ios/Cartridge/` | The app: screens, sound output, haptics, settings |

## Order and pull requests

| Task | Needs | Task | Needs |
| --- | --- | --- | --- |
| 2 Desktop sound | none | 12 Plug-in controllers | 5, 8 |
| 3 Play-test game | 2 | 13 Session and files | 6, 11, 12 |
| 4 One mGBA build | none | 14 The app plays | 3, 10, 13 |
| 5 GameCore | 2, 4 | 15 Controller motion | 5, 8, 9 |
| 6 Moment as bytes | 4 | 16 Controller picture | 14, 15 |
| 7 Proof and CI | 3, 5, 6 | 17 Dock and cartridge | 16 |
| 8 Shared numbers | 4 | 18 Haptics and controls screen | 14 |
| 9 Mock-up | none | 19 Everyone can use it | 17, 18 |
| 10 Keys under a thumb | 5, 9 | 20 Meter and real iPhone | 19 |
| 11 Sound and picture | 4 | | |

Tickets: the parent is CRT-115, and its children are one behind the task numbers. Task 2 is CRT-115.01 and Task 20 is CRT-115.19.

Task 9 waits on Khallil, so it is built early, straight after Task 2, and other work goes on meanwhile. One pull request a task, stacked in the order built, opened and left for Khallil to merge.

---

### Task 1: Land the decisions

**Files:** the spec, ADR-0018 to ADR-0020, the ADR index, the two amended ADRs, this plan, Found, `waveboard.json` and `.waveboard/tasks/`.

- [ ] **Step 1:** One ticket for each of Tasks 2 to 20 under a parent, area `ios` or `emulator`, dependencies as in the table, each AC naming its test command.
- [ ] **Step 2:** Run `waveboard task check --all --allow-blocked-drafts`. Expected: no errors.
- [ ] **Step 3:** Commit: `docs(ios): decide how the iPhone app plays, connects and saves`

### Task 2: The desktop plays sound

**Found:** A2. **Files:** Modify `src-tauri/src/emulator/{mgba_ffi,test_rom}.rs`.

- [ ] **Step 1:** Add `build_tone_rom() -> Vec<u8>` to `test_rom.rs`: turns sound on (`SOUNDCNT_X` 0x80, `SOUNDCNT_L` 0xFF77, `SOUNDCNT_H` 2) and starts a steady 440 Hz square wave on channel 1, then idles.
- [ ] **Step 2:** Failing test `a_playing_tone_is_heard`: run 30 frames, drain all sound, and expect the loudest sample above 1,000. It is 0 today. Add `silence_stays_silent` with the homebrew game: loudest is 0.
- [ ] **Step 3:** Set the `volume` default to `0x100` beside the other three in `MgbaCore::new`. Run `cargo test -p cartridge emulator`. Expected: pass.
- [ ] **Step 4:** Run the whole Rust check. Saves and moments made before this must still load: the existing state tests cover it.
- [ ] **Step 5:** Commit: `fix(emulator): play the game's sound`

### Task 3: A game that answers every key

**Found:** A3, A6. **Files:** Create `fixtures/play_test/{mod.rs,play_test.s}`, `src-tauri/src/emulator/play_test_game_tests.rs`. Modify `src-tauri/src/lib.rs`, `src-tauri/src/emulator/{mod,mgba_ffi}.rs`, `fixtures/README.md`.

**Produces:** `play_test_fixture::build_play_test_game() -> Vec<u8>`, exposed as `homebrew_fixture` is, and `square_centre(key: u16) -> (usize, usize)`.

- [x] **Step 1:** Failing tests with `MgbaCore`: each key lights only its own square; ten frames of Right move the dot ten pixels, and it stops at the edges; the bar is at a different place on each of 240 frames; the counter survives a new core with the save installed; A gives sound and no key gives silence; A and B sound different; the clock row changes when the clock is pinned a second later.
- [x] **Step 2:** Write the game in ARM assembly, assembled with `clang -target armv4t-none-eabi`, and commit its words beside the source as `fixtures/homebrew` does. Mode 3. Ten squares laid out like a controller, lit while held; a dot the D-pad moves one pixel a frame; a bar that crosses every 240 frames; A plays 440 Hz and B 880 Hz while held; Start adds one to a counter in the save chip and Select shows it as a row of blocks; a row shows the clock's seconds. Header code `CTPT`, which is our own and not a real game's. Leave 0xC4 to 0xC9 free.
- [x] **Step 3:** mGBA doesn't know our code, so the tests give the game its parts: `MgbaCore::fit_save_chip_and_clock(game_code: [u8; 4])`, called before `load_rom`, sets a 1 Mbit save chip and a clock for that code through mGBA's own config section `override.<code>`. Pinning the clock needs `MgbaCore::pin_clock(unix_seconds: i64)`. Both are compiled only for tests. The tests sit inside the crate so a plain `cargo test` runs them. Task 7 opens both to its example behind a `made-up-games` feature.
- [x] **Step 4:** Run `cargo test -p cartridge play_test_game`. Expected: pass. Commit: `test: add a made-up game that answers every key`

### Task 4: One mGBA build for both apps

**Found:** A4. **Files:**
- Create: `third_party/mgba-build.txt`, `ios/CoreShim/cartridge_core.{h,c}`, `ios/CoreShim/module.modulemap`, `ios/scripts/build-core.sh`, `ios/.gitignore`, `ios/CartridgeKit/Package.swift`, `ios/CartridgeKit/Tests/CartridgeKitTests/CoreShimTests.swift`
- Modify: `src-tauri/build.rs`

**Produces:** `mgba-build.txt`: first line `commit 26b7884bc25a5933960f3cdcd98bac1ae14d42e2`, then one `NAME=VALUE` a line, moved from the `.define` calls in `build.rs` except `CMAKE_INSTALL_*`. `build.rs` exports the commit as `MGBA_COMMIT`.

```c
typedef struct cc_core cc_core;
cc_core *cc_create(uint32_t sample_rate);                            // NULL when out of memory
void     cc_destroy(cc_core *);
bool     cc_load_game(cc_core *, const uint8_t *bytes, size_t len);  // copies bytes; resets
void     cc_reset(cc_core *);                                        // sets the sound rates again
void     cc_set_keys(cc_core *, uint16_t keys);
void     cc_run_frame(cc_core *);
const uint8_t *cc_pixels(const cc_core *);                           // 240*160 RGBA, alpha 255
size_t   cc_read_sound(cc_core *, int16_t *stereo, size_t max_frames);
size_t   cc_state_size(const cc_core *);
uint32_t cc_state_version(void);
const char *cc_commit(void);                                         // from mgba-build.txt
bool     cc_save_state(cc_core *, uint8_t *out, size_t len);         // len must match exactly
bool     cc_load_state(cc_core *, const uint8_t *in, size_t len);
bool     cc_state_has_save_chip(const uint8_t *in, size_t len);      // false for any other length. Added in Task 5
size_t   cc_copy_save(cc_core *, uint8_t *out, size_t max);          // the chip's bytes; returns full size
bool     cc_load_save(cc_core *, const uint8_t *bytes, size_t len);  // copies; does not reset
void     cc_remove_save(cc_core *);                                  // a blank chip; does not reset. Added in Task 5
void     cc_pin_clock(cc_core *, int64_t unix_seconds);              // for tests
void     cc_fit_save_chip_and_clock(cc_core *, const char code[4]);  // for made-up games; before cc_load_game
```

- [ ] **Step 1:** Move the flags. `build.rs` reads the file, watches it with `rerun-if-changed`, and stops with a clear message on a line without `=`. Run `cargo test -p cartridge emulator`. Expected: the same tests pass as before.
- [ ] **Step 2:** Write `build-core.sh`: `iphoneos` arm64, `iphonesimulator` arm64 and Mac arm64 + x86_64, in parallel, then `ios/build/CartridgeCore.xcframework`. It stops when the submodule is missing or its commit isn't the one in the file, and does nothing when neither the flags, the shim nor the commit changed. `--self-test` proves the three refusals with made-up inputs and builds nothing.
- [ ] **Step 3:** Failing tests that call the C layer directly, with the homebrew game's words built in the test: red, then green while A is held; alpha is 255 everywhere; a 100-byte file is refused; a state of the wrong length is refused; two states of the same moment are equal byte for byte; version is 7 and the commit matches the file.
- [ ] **Step 4:** Implement the C layer. Silent logger first, volume `0x100`, state buffers zeroed and aligned inside it.
- [ ] **Step 5:** Run `ios/scripts/build-core.sh && swift test --package-path ios/CartridgeKit`. Expected: pass. Commit: `feat(ios): build the desktop's emulator for iPhone`

### Task 5: The emulator from Swift

**Found:** A5. **Files:** Create `…/Emulator/{GameCore,KeySet}.swift` and `GameCoreTests.swift`.

```swift
public final class GameCore {            // not Sendable: owned by one thread
  public init(game: Data, soundRate: UInt32 = 48_000) throws(GameCoreError)
  public func run(keys: KeySet)
  public func withPixels<R>(_ body: (UnsafeRawBufferPointer) -> R) -> R
  public func readSound(into: UnsafeMutableBufferPointer<Int16>) -> Int   // stereo frames
  public func saveState() throws(GameCoreError) -> Data
  public func loadState(_ state: Data) throws(GameCoreError)              // keeps the newest save
  public func resume(state: Data, save: Data?) throws(GameCoreError)      // a moment and its save; no reset. Refused: nothing changes
  public var save: Data? { get }
  public func install(save: Data) throws(GameCoreError)                   // resets
  public static var stateVersion: UInt32 { get }; public static var emulatorCommit: Data { get }
}
public enum GameCoreError: Error, Equatable, Sendable { case notAGame, stateRefused, saveRefused, saveMissing, noMemory }
public struct KeySet: OptionSet, Hashable, Sendable { public let rawValue: UInt16 }  // .a … .l
```

- [ ] **Step 1:** One failing test for each of the nine rules in A5, named for what a player would lose: a save never gets shorter than the one installed; loading an old state keeps the current save; a chip found late still gets its save; `resume` puts back the moment's own save; a new game never starts with the last game's save; an empty save is refused; sound keeps its rate after a reset.
- [ ] **Step 2:** Implement. Run `swift test --package-path ios/CartridgeKit --filter GameCore`. Expected: pass. Commit: `feat(ios): run a game from Swift with the desktop's save rules`

### Task 6: A moment as bytes

**Files:** Create `src-tauri/src/emulator/moment.rs`, `…/Emulator/Moment.swift`, `fixtures/shared/moment.bin` (made up), and tests. Modify `src-tauri/src/emulator/mod.rs`.

The same layout in Rust and Swift, all little-endian: `"CRTMOMT1"` · game SHA-256 (32) · mGBA commit (20) · state version (u32) · save length (u32) · state length (u32) · save bytes · state bytes. Both lengths come first, so a copy cut short inside the state is caught.

Both readers refuse in the same order: a wrong first 8 bytes is `NotAMoment`; a header cut short is `Truncated`; either length over its limit is `TooLarge`, even when bytes are missing too; missing bytes are `Truncated`; an empty state or extra bytes at the end are `NotAMoment`. `OtherGame` is checked before `OtherEmulator`.

```rust
pub struct Moment { pub game_sha256: [u8; 32], pub mgba_commit: [u8; 20], pub state_version: u32, pub save: Vec<u8>, pub state: Vec<u8> }
impl Moment { pub fn to_bytes(&self) -> Vec<u8>; pub fn from_bytes(bytes: &[u8]) -> Result<Self, MomentError>;
              pub fn fits(&self, game_sha256: &[u8; 32]) -> Result<(), MomentError>; }
pub enum MomentError { NotAMoment, Truncated, TooLarge, OtherGame, OtherEmulator }   // save over 256 KiB, state over 1 MiB
```

```swift
public struct Moment: Equatable, Sendable { public var gameSHA256, mgbaCommit: Data; public var stateVersion: UInt32; public var save, state: Data
  public init(bytes: Data) throws(MomentError); public var bytes: Data { get }
  public init(gameSHA256: Data, mgbaCommit: Data, stateVersion: UInt32, save: Data, state: Data)
  public func check(game sha256: Data) throws(MomentError) }
extension GameCore { public func resume(_ moment: Moment) throws(GameCoreError) }   // an empty save means none
```

- [ ] **Step 1:** Failing tests on both sides: a round trip is equal; both read `moment.bin` to the same fields and write it back unchanged; every shorter copy is `Truncated` or `NotAMoment`; a declared save of 300 KiB is `TooLarge` before anything is allocated; an empty save is none; another game, commit or version is refused by name.
- [ ] **Step 2:** Implement both. Run `cargo test -p cartridge moment` and `swift test --package-path ios/CartridgeKit --filter Moment`. Expected: pass. Commit: `feat(emulator): keep a running game's moment as bytes`

### Task 7: Prove a moment moves, and keep proving it

**Found:** A1, A3, A6, B8. The investigation already passed. This makes it a check that runs on every change. **If a pair fails, stop and tell Khallil.**

**Files:** Create `src-tauri/examples/moment_probe.rs`, `ios/CartridgeKit/Sources/moment-probe/main.swift`, `ios/scripts/check-moments.sh`, `.github/workflows/ci-ios.yml`. Modify `src-tauri/{Cargo.toml,src/emulator/mod.rs}`, `docs/contributing.md`, ADR-0018.

- [ ] **Step 1:** A `made-up-games` cargo feature opens `test_rom`, `pin_clock` and `fit_save_chip_and_clock` to the example, which lists it under `required-features`. Both probes take the same commands, with the clock pinned to 1,767,225,600 and `TZ=UTC`: `games <dir>` (Rust only; homebrew, battery, flash and play-test games), `write <game> <out>` (120 frames with keys `frame % 7 == 0 ? A : 0`, then a moment) and `play <game> <moment>` (resume, 60 more frames, then print the SHA-256 of all 60 pictures, of the state, of the save and of the sound).
- [ ] **Step 2:** `check-moments.sh` runs every writer against every player for each game: Rust arm64, Rust x86_64, Swift arm64, Swift x86_64 under Rosetta, and the Swift simulator build. It compares loaded with loaded, prints a table and exits 1 on any difference. A target this machine can't run is `not run`, never a pass. It makes its own simulator and deletes it.
- [ ] **Step 3:** Prove the check can fail: `CARTRIDGE_PROBE_BREAK=1` flips one state byte, and the script must exit 1.
- [ ] **Step 4:** Run it. Expected: every cell `same` or `not run`. Put the table in the pull request and the result in ADR-0018 under Executed.
- [ ] **Step 5:** `ci-ios.yml`, on `macos-latest`, only for changes to `ios/**`, `third_party/**`, `fixtures/{shared,play_test}/**` and `src-tauri/src/emulator/**`: build the core, `swift test`, `check-moments.sh`. Add its row to `docs/contributing.md`.
- [ ] **Step 6:** Commit: `test(emulator): prove a running game moves between desktop and iPhone`

### Task 8: Shared numbers

**Found:** C1, C4, C7, C8. **Files:** Create `fixtures/shared/{springs,schemes,keys,controller-defaults}.json`, `scripts/shared-fixtures.mjs`, `…/Motion/{Spring,Axis}.swift`, `…/Look/Scheme.swift`, their tests, `src/ui/sharedFixtures.test.ts`, `src-tauri/tests/shared_fixtures.rs`.

```swift
public enum Spring: String, CaseIterable, Sendable { case press, arrive, land, settle
  public var frequency: Double { get }; public var damping: Double { get } }
public struct SpringState: Equatable, Sendable { public var value, velocity: Double
  public mutating func step(to target: Double, _ spring: Spring, dt: Double, reduced: Bool) -> Bool }   // true while moving
public struct Axis: Equatable, Sendable { public private(set) var value, velocity: Double; public var target: Double
  public init(_ value: Double, _ spring: Spring); public mutating func place(_: Double, velocity: Double)
  public mutating func kick(_ velocity: Double); public mutating func step(_ dt: Double, reduced: Bool) -> Bool }
public struct Scheme: Sendable, Identifiable { public static let all: [Scheme]; public let id, name: String
  public let film, body, deep, metal: SIMD3<Float>; public let ridges: [SIMD3<Float>] }     // linear sRGB
```

- [ ] **Step 1:** `shared-fixtures.mjs` writes the JSON from the TypeScript sources: spring constants with 30 steps from 0 to 1 at 1/60 s and one reversal at step 10; each scheme's film, body, deep, the fixed metal from C4 and 12 ridge colours as linear sRGB to 6 places; the ten key bits; the Nintendo and Xbox orders, dead zone .35, and fast, tray and load-version buttons. The last three are decided in the JSON itself, since the desktop has none.
- [ ] **Step 2:** Failing tests: TypeScript compares its sources with the files; both compare springs to 1e-12, and Swift compares colours to 1e-5; Rust compares the key bits with `emulator::core`. Colours reach Swift as resources of the package.
- [ ] **Step 3:** Port `stepSpring` and `Axis`. Run `npx vitest run src/ui/sharedFixtures.test.ts`, `cargo test -p cartridge --test shared_fixtures` and `swift test --package-path ios/CartridgeKit --filter Shared`. Expected: pass. Commit: `test: share design numbers between desktop and iPhone`

### Task 9: The moving mock-up

A throwaway, so Khallil can judge the look and movement on their own phone before it is built.

**Found:** C2, C3, C4. The desktop's sizes and `controller.frag` can't be used unchanged: copy the shader and turn its body, trace and shoulder numbers into settings.

**Files:** `wireframes/iphone-companion/` only. Untracked, never committed.

- [x] **Step 1:** Build one web page for a phone screen that uses the desktop's materials, light and springs, with a made-up picture in place of the game: upright and sideways, all ten keys by touch, the tray following a finger, a suggestion arriving, hold to approve, pulling the cartridge down to load, a controller attaching and leaving, and all eight schemes.
- [x] **Step 2:** Check it at 393 × 852 and 852 × 393 in the browser pane, with Reduce Motion on and off.
- [x] **Step 3:** Publish it as a private artifact and give Khallil the link to open on an iPhone.
- [x] **Step 4: Stop until Khallil approves the look.** Write the approved sizes and any changed rule into the spec and `docs/design-language.md`, including the shelf's exception to "one cartridge on screen" and hold to approve. Commit those two: `docs(design): add the iPhone's controller, tray and shelf`

### Task 10: Keys under a thumb

**Found:** C2, C8. **Files:** Create `…/Input/ControllerLayout.swift`, `…/Input/TouchTracker.swift`, and tests.

**Interfaces — Produces:**

```swift
public struct Insets: Equatable, Sendable { public var top, leading, bottom, trailing: CGFloat }
public struct Pad: Equatable, Sendable { public let centre: CGPoint; public let radius: CGFloat }
public struct KeyArea: Equatable, Sendable { public let key: KeySet; public let drawn, touch: CGRect }
public struct ControllerLayout: Equatable, Sendable {
  public init(size: CGSize, safeArea: Insets, scale: Double, lift: Double)   // scale 0.85…1.2, lift 0…1, 0.5 as approved; `sizes` and `heights` are what differs here
  public let attachedGameFrame, attachedDockFrame, attachedRoundKey, cartridge, sceneFrame: CGRect
  public let gameFrame, dockFrame: CGRect
  public let dpad: Pad; public let keys: [KeyArea]; public let roundKey: CGRect
  public let scene: ControllerScene }             // what the renderer draws, in scene units
public struct ControllerScene: Equatable, Sendable { public struct Key: Equatable, Sendable { public let key: KeySet; public let centre, half: SIMD2<Float>; public let angle, corner: Float }
  public struct Trace: Equatable, Sendable { public let start: SIMD2<Float>; public let run, pin: Float }   // straight from its key's edge to run, across to pin, into the dock
  public let keys: [Key]; public let traces: [Trace]; public let bodyCentre, bodyHalf, dock: SIMD2<Float>; public let bodyCorner, halfWidth, shoulder: Float
  public func onScreen(_ point: SIMD2<Float>, height: Float = keyTop, in frame: CGRect) -> CGPoint }   // the desktop's tilted camera
public struct TouchTracker { public init(layout: ControllerLayout)
  public mutating func began(_ id: Int, at: CGPoint)
  public mutating func moved(_ id: Int, to: CGPoint)
  public mutating func ended(_ id: Int)
  public mutating func releaseAll()
  public var keys: KeySet { get } }
```

Rules the tests fix: the D-pad gives eight equal 45° directions, nothing within 9 points of its middle (the approved look), and keeps its finger until lifted. Within 9 points of the middle between A and B, measured along the line from one to the other, a finger presses both. A finger that starts on A or B can slide between them, but never onto Start, Select, L or R. A finger more than 12 points outside its key's area presses nothing, and presses again when it comes back; for A and B, outside both areas. Only the D-pad keeps following a finger that strays. A finger that starts on nothing presses nothing. The drawn and touch areas are placed first, in points, with no touch area under 44. The scene is worked out from them, so that `onScreen` puts each key where its area is.

- [ ] **Step 1:** Failing tests, each at 375 × 667, 393 × 852, 402 × 874, 440 × 956 and their sideways sizes where layout matters:

```swift
@Test func everyAreaIsAtLeast44PointsAndNoneOverlap()
@Test func gameKeepsThreeToTwoAndFitsTheSafeArea()
@Test func dpadDirectionsByAngle()               // 0° right, 45° right+up, 90° up …
@Test func dpadFollowsAThumbThatLeavesIt()
@Test func slidingFromAToBPressesBothOnTheWay()
@Test func keyHeldByTwoFingersStaysDownUntilBothLift()
@Test func touchAreasSitOverWhatIsDrawn()         // each area holds its key's four projected corners
@Test func releaseAllForgetsFingersStillDown()   // later moves of those fingers press nothing
```

- [ ] **Step 2:** Implement with the sizes approved in Task 9. Run `swift test --package-path ios/CartridgeKit --filter Input`. Expected: pass.
- [ ] **Step 3:** Commit: `feat(ios): follow thumbs across the on-screen controls`

### Task 11: Sound and picture together

**Files:** Create the four files in `…/Pacing/`, and tests.

**Interfaces — Produces:**

```swift
public struct FramePacer { public init()
  /// How many game frames to run for this screen refresh: usually 0 or 1, never above 4 × speed.
  public mutating func framesDue(at time: Double, refreshInterval: Double, speed: Int) -> Int
  public var gameRate: Double { get } }            // 60 while the screen gives 60 or 120, else 59.7275
public final class SoundRing: @unchecked Sendable { public init(frames: Int)      // one writer, one reader
  public func write(_: UnsafeBufferPointer<Int16>) -> Int
  public func read(into: UnsafeMutableBufferPointer<Int16>) -> Int
  public var filled: Int { get } }
public struct RateControl { public init(target: Int, limit: Double = 0.005)
  public mutating func adjustment(filled: Int) -> Double }   // 0.995…1.005, on top of gameRate / 59.7275
public struct Resampler { public mutating func process(_ input: UnsafeBufferPointer<Int16>, ratio: Double,
    into: UnsafeMutableBufferPointer<Int16>) -> Int }   // stereo frames written
```

**Found:** B4. `SoundRing` uses `Synchronization.Atomic` indices, with acquire and release order. `Resampler` is a 4-point Hermite curve that keeps its position between calls. The target is 2.5 game frames of sound.

- [ ] **Step 1:** Failing tests:

```swift
@Test func oneFramePerRefreshAt60AndEverySecondAt120()
@Test func normalSpeedAt30And24Hz()              // 10 s → 597 ± 1 frames
@Test func aLongStallDoesNotFastForward()        // 2 s gap → at most 4 frames
@Test func speedFourRunsFourFrames()
@Test func tenMinutesWithClocks03PercentApart()  // both signs: ring never empty or full after 1 s
@Test func adjustmentNeverPassesHalfAPercent()
@Test func resampledSineKeepsPitchAndLevel()     // 440 Hz, ratio 1.0046: frequency ± 0.1 Hz, level ± 0.1 dB
@Test func ringLosesNothingAcrossTwoThreads()    // 1,000,000 frames
```

- [ ] **Step 2:** Implement. Run `swift test --package-path ios/CartridgeKit --filter Pacing`, and again with `--sanitize=thread`. Expected: pass, no reports. The second run is required: only it can see a wrong memory order.
- [ ] **Step 3:** Commit: `feat(ios): keep sound and picture in step`

### Task 12: Plug-in controllers

**Found:** B5, C8. **Files:** Create `…/Input/ControllerMap.swift`, `…/Input/InputMixer.swift`, `…/Input/ControllerWatcher.swift`, and tests.

**Interfaces — Produces:**

```swift
public enum PadButton: String, Codable, CaseIterable, Sendable { case south, east, west, north, l1, r1, l2, r2, menu, options, l3, r3, up, down, left, right }
public struct PadState: Equatable, Sendable { public var pressed: Set<PadButton>; public var stick: SIMD2<Float> }
public enum AppAction: String, Codable, CaseIterable, Sendable { case fast, tray, loadVersion }
public struct ControllerMap: Codable, Equatable, Sendable { public static let nintendo, xbox: ControllerMap
  public var keys: [String: PadButton]; public var actions: [String: PadButton]; public var deadZone: Float }   // names as text, so unknown ones can be skipped
public struct InputMixer { public init()
  public mutating func touch(_: KeySet, at time: Double)        // a tap lasts at least 0.080 s
  public mutating func pad(_: PadState?, map: ControllerMap)
  public mutating func holdUntilReleased()          // the screen, controller and keyboard each wait until let go
  public mutating func keys(at time: Double) -> KeySet; public var actions: Set<AppAction> { get } }
```

Defaults: east A, south B, menu Start, options Select, l1 L, r1 R, r2 fast, l2 tray, r3 loadVersion. Xbox order swaps east and south. In this plan the tray action only pauses, and loadVersion does nothing: later plans give them their work.

- [ ] **Step 1:** Failing tests: defaults equal `controller-defaults.json`; stick and D-pad both move, stick at 0.34 doesn't and at 0.36 does; GameController's stick is positive up; touch and pad together are joined; a 10 ms tap is held for 80 ms, and `holdUntilReleased()` ends it at once; `pad(nil)` while A is held leaves no key; after `holdUntilReleased()` a held A gives nothing until it is lifted and pressed again; giving a button a second job clears its first; a map saved by a newer version keeps what is known and skips the action it doesn't know; a map that can't be read at all gives the defaults.
- [ ] **Step 2:** Implement, then `ControllerWatcher` over `GCController` and `GCKeyboard`: newest controller wins, changes arrive through value handlers, `preferredSystemGestureState = .disabled` on Menu and Options, marks from `sfSymbolsName`. It needs a protocol, `PadSource`, so tests can supply a pretend one. "Attached" follows connect and disconnect notices, never a count.
- [ ] **Step 3:** Run `swift test --package-path ios/CartridgeKit --filter Controller`. Expected: pass.
- [ ] **Step 4:** Commit: `feat(ios): play with plug-in controllers`

### Task 13: A game that keeps itself

**Found:** A3, A5, B3, B6. **Files:** Create `…/Emulator/{GameSession,GameLoop,PictureBoxes,SaveFiles,SaveKeeper}.swift`, `…/Pacing/SoundMaker.swift` and tests.

**Interfaces — Produces:**

```swift
@MainActor @Observable public final class GameSession {
  public init(game: Data, files: SaveFiles) throws   // a file that can't be read stops it, so no blank save replaces it
                                                     // tests may also give a clock and the queue saves are written on
  public var input: InputMixer                    // the screen and the watcher write here
  public private(set) var state: State            // .playing, .paused(PauseReason)
  public var notice: Notice? { get }              // .saveSetAside, .momentSetAside, .notKept: the first not dismissed
  public func dismiss(_ notice: Notice)           // the one the player saw
  public func resume(); public func pause(_ reason: PauseReason)   // pausing writes both files, without waiting
  public var speed: Int                           // 1, 2, 4
  public func leaveForeground()                   // returns after the files are written. Call it before opening the game again
  public nonisolated var framesPlayed: Int { get }
  // From a thread that never draws:
  public nonisolated func screenRefreshed(at time: Double, interval: Double)       // wakes the game's thread
  // From the drawing thread:
  public nonisolated func withNewestPicture(_ body: (UnsafeRawBufferPointer) -> Void)
  // From the audio thread:
  public nonisolated let sound: SoundRing }       // already stretched to the speaker's rate
public enum PauseReason: Equatable, Sendable { case person, tray, controllerLeft, leftApp }
public struct SaveFiles: Sendable { public init(folder: URL)
  public func write(save: Data, number: UInt64) throws         // one folder for each game
  public func write(moment: Moment, number: UInt64) throws
  // The newest good save, and a moment to go on from. `play` tries the moment before any file moves.
  public func load(gameSHA256: Data, play: (Moment) throws -> Void) throws -> Loaded }
```

`resume(state:save: nil)` throws `saveMissing` when the state has a save chip, so a lost save never blanks one. When a moment had a save and its file is missing or damaged, start the game with the newest good save instead. Refuse a save over 256 KiB before writing a moment, or it can't be read back. The moment is written first, since it holds the save too.

The save is also written during play. Every two seconds of play the game's thread reads it between frames, and `SaveKeeper` writes it on a queue of its own if it isn't on disk yet. A look can land while the game is partway through saving, so a changed save waits until two looks in a row agree, or until the fifth look if it never settles. When play pauses for any reason, the moment and the save are written together at once on the same queue, and play doesn't wait for them. That happens once for each pause, and nothing more is written until the game goes on or the app leaves. Leaving writes both too, and waits for them and for any write before them, so an older save never lands last. If a write fails, the game plays on and the player is told once. The next look tries the save again, but the moment waits for the next pause or for leaving. The warning goes once neither is failing. A crash loses about four seconds of saving, or ten if the save never settles.

A save is settled once two looks, two seconds of play apart, have agreed on it. One that a pause or leaving finds equal to the last look isn't, since that look may have been a frame ago. A save that isn't settled may be half-made, so before it replaces the file `save`, that file gets a second name, `save.before`, unless there is one already. It is a hard link, so it takes no room and `save` is never missing. A settled write removes `save.before` after it lands, so until then `save.before` holds an earlier save, if there was one and it could be kept, also after a restart. If the moment can't be written, a pause leaves `save` alone unless the new save is settled, and the looks write it later. Leaving always writes the newest save, since no look follows. If the second name can't be given, a pause and the fifth look leave `save` alone, and leaving still replaces it. `load` never uses or removes `save.before`. Offering it to the player is a later ticket.

Both files carry a number inside what the checksum covers, and the next one written is higher than any read. A save and a moment written together share theirs. `load` gives the newest good save, even one found only inside a moment for another version of the game or another emulator. It offers the moment only when no save is newer. A damaged file is set aside as `….damaged-1`, and a moment that can't run here as `moment.other-1`, once a save found only inside it is on disk as `save`. Nothing is deleted.

`GameCore` runs on one thread of its own. The session is told each screen refresh and its time, so tests drive it without a screen. The newest finished picture passes to the renderer through a triple buffer. Save files are checksummed and replaced whole, as ADR-0009 does on the desktop, left out of backups, with `completeUntilFirstUserAuthentication` protection.

- [ ] **Step 1:** Failing package tests: only normal speed makes sound, and faster play leaves nothing behind to be heard later, as on the desktop; a save written, then loaded, is equal; a flipped byte sets the file aside unchanged and reports it; `leaveForeground()` has both files on disk when it returns, and keys are empty; reopening continues on the same frame's picture; a moment for another game isn't loaded; `controllerLeft` pauses.
- [ ] **Step 2:** Implement the session and files. Run `swift test --package-path ios/CartridgeKit --filter Session`. Expected: pass. Commit: `feat(ios): keep a game running and its save safe`

### Task 14: The app plays

The first thing that can be held and played, with plain drawing.

**Found:** B1 to B7. **Files:** Create `ios/Cartridge.xcodeproj` (file-system-synchronised groups), `ios/Info.plist`, `ios/Shared.xcconfig`, `ios/Cartridge/{CartridgeApp,GameScreen,GameView,TouchPad,SoundOutput}.swift`, `…/Look/{GameRenderer.swift,Game.metal.txt}`, `…/Pacing/ScreenWatch.swift`, `ios/CartridgeUITests/`, `ios/scripts/check-app.sh`.

- [ ] **Step 1:** Create the project and app. Sharp whole-number scaling where it fits and nearest-neighbour otherwise. A plain `CADisplayLink`, on a thread that never draws, tells the session of each refresh with the link's own interval. A `CAMetalDisplayLink` on another thread only draws, so a busy graphics chip can't make the game or its sound late. `ScreenWatch` decides when both rest. `AVAudioSourceNode` reads the ring. `CADisableMinimumFrameDurationOnPhone` on, system swipes deferred without hiding the overlays, screen kept awake while playing. Save when the app stops being active. Debug builds include the play-test game written by the probe, and fit its save chip and clock before loading it; release builds include none and say "No games yet".
- [ ] **Step 2:** UI tests on the iPhone 18 Pro simulator: holding Right moves the dot (read through a debug-only accessibility value); going to the Home screen and back continues; a pretend controller leaving pauses; a `GCVirtualController` and a typed key each move the dot. `check-app.sh` makes an unsigned release build and fails if it holds a game.
- [ ] **Step 3:** Run `xcodebuild test -project ios/Cartridge.xcodeproj -scheme Cartridge -destination 'platform=iOS Simulator,name=iPhone 18 Pro'`. Expected: pass. Play it by hand in the simulator, upright and sideways.
- [ ] **Step 4:** Commit: `feat(ios): play a game on iPhone`

### Task 15: How the controller moves

**Found:** C1, C7. **Files:** Create `…/Motion/ControllerMotion.swift` and tests.

```swift
public struct ControllerMotion {
  public init(scene: ControllerScene); public var scene: ControllerScene     // a new one when the phone turns
  public mutating func hold(_ keys: KeySet, roundKey: Bool); public mutating func setAttached(_: Bool)
  public mutating func move(_: CartridgeMove); public var cartridge: CartridgeSeat               // Task 17: drag, drop, cancel, tap, pressIn
  public mutating func dragCartridge(to: Double); public mutating func dropCartridge() -> Bool   // true: seated
  public mutating func cancelDrag()                                         // interrupted: back where it was
  public mutating func tapCartridge() -> Bool; public mutating func seatCartridge()              // true: it was out
  public mutating func advance(_ dt: Double, reduced: Bool) -> Bool     // false: nothing left to draw since the last call
  public var pose: ControllerPose { get } }
public struct ControllerPose: Equatable, Sendable { public struct Pulse: Equatable, Sendable { public var age, from: Float; public var pressed: Bool }
  public var sink, glow: [Float]; public var pulses: [[Pulse]]      // ten keys, then the round key; five pulses for each of the ten, newest first
  public var lift, pitch, yaw, dockDip, present, seat, dockShown, roundKeyUp: Float }      // lift −.33 sunk, 0 up; present 0…1; seat 1 out, 2 in, a little past each as it arrives
```

Where the approved mock-up and the desktop differ, the mock-up wins:

- A real controller arriving sinks the keys on Settle. When it leaves they rise straight up on Land, with no extra lift, no tip and no knock on the dock.
- Seating knocks the dock with a fixed 1.5, once, and only when the cartridge was let go more than .15 out. A tap on a seated cartridge nudges it with .8, and on one that is out presses it in.
- The body leans by where each key is drawn, scaled by the drawn body's own size, and is level while the keys are down. The arrows lean it their own way.
- The pull goes two lifts high and then stretches to 2.25. The first lift takes 2.2 times the finger's way (`CartridgePull`).
- The caller keeps the keys down until the game is nearly home, by calling `setAttached(false)` only then (Tasks 14 and 16).
- The dock fades out on Settle at its old place, jumps, and fades in at the new one. The pose carries it as `dockShown`, and the round key that stands by itself as `roundKeyUp` (Task 17).

- [ ] **Step 1:** Failing tests with the numbers in C7: a held key's glow passes .6 within 50 ms and is under .05 by 300 ms after release; a sixth press drops the oldest pulse; Right alone leans right, and Left with Right doesn't lean; `advance` returns false within 1.5 s of the last change; attaching halfway through leaving keeps its speed with no jump; a seating cartridge dips the dock once, as deep from anywhere, and the keys coming back never do; an interrupted pull puts the cartridge back; with `reduced`, one `advance` reaches the end, the lean included, and returns true, and the next returns false; a cartridge let go past 60% seats, and otherwise springs back.
- [ ] **Step 2:** Implement. Run `swift test --package-path ios/CartridgeKit --filter Motion`. Expected: pass. Commit: `feat(ios): move the controller as the desktop does`

### Task 16: The controller's picture

**Found:** B2, B3, C2 to C6. **Files:** Create `…/Look/{ControllerRenderer,FlatController}.swift`, `…/Look/Controller.metal.txt`, `…/Look/key-marks.png` (made once from `src/emulator/controller/glyphs.ts` in a browser, since Node has no canvas), `ios/Cartridge/ControllerView.swift`, approved pictures in `ios/CartridgeKit/Tests/CartridgeKitTests/Approved/`. Modify `THIRD_PARTY_LICENSES.md` if the font's marks ship.

- [ ] **Step 1:** Port the shapes, light and materials, with the settings `ControllerScene` gives. Leave out the agent's colours and sheets.
- [ ] **Step 2:** Draw as C3 says: everything, at a lower size while moving; 12 mixed frames at rest, or as few as 2 on a slow phone, in at most 24 refreshes; then stop the display link. Its own layer and queue, so a slow controller never delays the game's picture.
- [ ] **Step 3:** `FlatController` shows the same states in solid colour. Use it when the Metal pipeline can't be made, and with Increase Contrast.
- [ ] **Step 4:** In `swift test`, draw without a screen and compare rest, A held, a D-pad diagonal and attached, in Cobalt and Amber, with the approved pictures: at most 0.5% of pixels differing by more than 8 of 255. A test also expects no drawing one second after the last press. Put them beside the desktop's for Khallil to compare by eye.
- [ ] **Step 5:** Commit: `feat(ios): cast the desktop's controller at hand size`

### Task 17: The dock and cartridge

**Found:** B2, C3, C5, C6. **Files:** Create `…/Look/{DockRenderer,WindowPicture}.swift`, `…/Look/{Dock,Cartridge}.metal.txt`, `…/Input/{DockPeek,CartridgePull,CartridgeControl}.swift`, `…/Motion/CartridgeSeat.swift`, `ios/Cartridge/ThreadCount.swift`, more approved pictures. Modify `GameSession.swift`, `SaveFiles.swift`, the controller's files and the app's.

- [x] **Step 1:** Port the approved mock-up's dock and cartridge, which win over `dock.frag` and `cast.frag`. Draw back, cartridge, front over the controller, moved by `dockDip` and `seat`. Each is kept and drawn again only when what it shows changes. The window shows the game as it was when it was opened. One ridge, and nothing that claims a version or a connection.
- [x] **Step 2:** With a real controller attached, the first touch only brings the dock and the round key up, for three seconds. They stay while a finger is on them or the cartridge is out.
- [x] **Step 3:** Pull the cartridge up with a finger. Let go at .4 lifts or less, it springs back and the game goes on. Higher, it stays out and the game pauses with its own reason, `out`: nothing plays on until it is pressed in, by a finger, a tap, VoiceOver or the controller's "load version" button. Leaving the app puts it home, and the game stays paused.
- [x] **Step 4:** Pressed back in, it asks "Start again from your last save?" with **Keep playing** first. While the save may be half made, the question says so and to keep playing for a few seconds first. **Start again** keeps the game as leaving does, then opens it from its newest save. The moment stays on the phone until the new game writes its own. If the game can't be kept, it doesn't start again. The game's threads and textures are used again.
- [x] **Step 5:** In `swift test`, compare seated, half up and out, in Cobalt and Amber, and seated sideways. UI tests: a short pull springs back and changes nothing; a full pull pauses and asks; Keep playing leaves the dot where it was; Start again starts from the save; starting again ten times leaves no thread behind. Commits: `feat(ios): cast the cartridge's dock`, `cast the cartridge in its dock`, `show the cartridge in its dock`, `bring the dock up beside a real controller`, `start a game again from its last save`, `seat the cartridge by hand`

### Task 18: Haptics and the controls screen

**Found:** B6, B7, C8. **Files:** Create `ios/Cartridge/{HapticPlayer,ControlsScreen}.swift`, `…/Input/{Haptics,ControlSettings,ControlsKeeper}.swift` and tests. Modify `GameScreen.swift`, `CartridgeApp.swift` and `ControllerLayout.swift`.

- [x] **Step 1:** Failing test with a recording player: ten key changes in one frame give one tap. Then: a light tap on press and a softer one on release, a firm knock when the cartridge seats, none while a controller is attached or when turned off. An iPhone or simulator without haptics is normal, not an error.
- [x] **Step 2:** The controls screen: size, height, haptics, Xbox order, and changing a button by pressing it. A button already in use says what it does now and swaps. Settings are kept for upright, sideways and each kind of controller (done, before the screen). Every part works from a controller, with a visible focus mark.
- [x] **Step 3:** UI test: change A to west with the pretend controller, relaunch, and it is still west. Commit: `feat(ios): set the controls to suit your hands`

### Task 19: Everyone can use it

**Found:** B7. **Files:** Modify the screens in `ios/Cartridge/`. Create `ios/CartridgeUITests/AccessibilityTests.swift`.

- [x] **Step 1:** Failing UI tests: `performAccessibilityAudit()` passes on the game and controls screens, upright and sideways; every key is found by name and can be held; at the largest text size nothing is cut off; with Reduce Motion nothing moves between states.
- [x] **Step 2:** Every key is a VoiceOver button that can be held, with direct touch on the D-pad. Words outside the keys follow the text size. Commit: `feat(ios): play with VoiceOver, large text and less motion`
- [x] **Step 3:** Everything that happens is said once: a pause, a controller coming or going, a message, and the wait for a button with how it ended. VoiceOver goes to the title as Controls opens and back to its button as it closes. A controller that lacks the button chosen for A or B borrows a free one, which is never saved, and Controls says so. Commit: `feat(ios): say what happens once, and never lose A or B`

### Task 20: Measure it on a real iPhone

**Found:** A1, B7. **Files:** Create `ios/CartridgeKit/Sources/CartridgeKit/Pacing/Meter.swift`, `ios/README.md`.

- [x] **Step 1:** A meter with signposts, in a release only when `METER` is set for a measuring build: press to picture in frames, frames repeated or skipped, the longest gap between the game's refreshes, controller frames a second beside how often sound ran dry, ring lowest and highest, GPU time for the game and for the controller, and how long shaders take to compile at launch. It writes one summary line that can be copied. Its arithmetic is tested.
- [x] **Step 2:** `ios/README.md`: how to build the core, run tests, add an Apple account in Xcode, set `Signing.local.xcconfig` and install on an iPhone, and what a free account limits.
- [ ] **Step 3:** Full check: every command under "Verification" in `AGENTS.md`, `swift test`, `check-moments.sh`, and the UI tests. Record a short simulator clip of the play-test game for Khallil.
- [ ] **Step 4: On Khallil's iPhone,** once an account is in Xcode: run `moment-probe play` in the app against a Mac's moment, then ten minutes each upright with touch and sideways with a real controller. Record the meter's line against the spec's targets, Low Power Mode, an incoming call, and pulling the controller out. Anything that misses a target is a new ticket with its number. Without an iPhone, report these as **not checked**, never as passed.
- [ ] **Step 5:** Commit: `feat(ios): measure how playing feels`

## What this plan leaves for the next ones

Pairing, getting versions, carrying a running game over the network, the tray's notes and suggestions, the shelf, Tailscale, **Stay available**, and the IPA script. Task 9's mock-up shows the tray and shelf so the look is settled once, but Tasks 10 to 20 build only the game screen and its controls.
