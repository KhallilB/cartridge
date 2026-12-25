# iPhone App, Steps 1 and 2: What We Found

Facts the tickets for `2026-12-24-iphone-play.md` build on. Read only the part your ticket names. Line numbers are from commit `9aee3a4`.

Each fact is marked **checked** (run or read here), or **likely** (read about, not run here).

## Part A. The emulator

### A1. A running game does move (checked)

Every build that runs on this Mac read every other's moments and played on identically: desktop Rust on Apple silicon, Mac Apple silicon, Mac Intel under Rosetta, and the iOS simulator. 120 frames, a moment, 60 more frames. Four writers, four players, two ways of loading, four games: 128 loads, with equal pictures, final state and save.

**Not proven:** a real iPhone (its code differs from the simulator's in 43 of 87 files), the Rust build on Intel, EEPROM saves, real games, and GitHub's runner. The homebrew and battery games barely draw, so the game that reads the clock and plays sound is the strong case.

A game that carries on without a stop differs slightly in its last sound samples from one that was saved and loaded. Compare loaded against loaded.

### A2. The desktop plays no sound (checked)

mGBA takes its volume from a setting (`third_party/mgba/src/gba/core.c:297`). Unset means 0, and `src-tauri/src/emulator/mgba_ffi.rs:144-147` never sets it. With a made-up game playing two notes, the loudest sample is 0. With `volume` at `0x100` it is 15419. The existing test only counts samples, so it passes on silence.

Volume also changes state bytes 0x390 to 0x3CF, so **both apps must use `0x100`**.

### A3. The clock

- A game that reads the cartridge clock gives different results on every run unless the clock is fixed. For tests: `core->rtc.override = RTC_FAKE_EPOCH; core->rtc.value = seconds * 1000`. It follows the saved frame count and survives a reset.
- Set `TZ=UTC` as well. mGBA uses local time, and Tokyo and UTC gave different pictures.
- The clock's offset is **not** in a moment. It is in the save, in 16 bytes after the chip's own. mGBA reads those bytes only when the game resets (`GBASavedataRTCRead`, called from `GBAOverrideApply`), so attaching a save doesn't carry the clock. On a fresh core, put the save in with a reset first (`install`), then load the moment. `rewind` in `mgba_ffi.rs:477-484` attaches and restores without a reset, which is enough only on a core that already has the game's clock.

### A4. Building

`cmake -S third_party/mgba -B <out> -G "Unix Makefiles" -DCMAKE_BUILD_TYPE=Release <shared flags>`, then `cmake --build <out> --target mgba -j3`.

| Slice | Extra settings | Time | Size |
| --- | --- | --- | --- |
| iPhone, simulator | `CMAKE_SYSTEM_NAME=iOS`, `CMAKE_OSX_SYSROOT=iphoneos` or `iphonesimulator`, `CMAKE_OSX_ARCHITECTURES=arm64`, `CMAKE_OSX_DEPLOYMENT_TARGET=26.0` | 45 s | 1.2 MB each |
| Mac | `"CMAKE_OSX_ARCHITECTURES=arm64;x86_64"` | 77 s | 2.5 MB |

The XCFramework is 4.8 MB. Put `link framework "CoreFoundation"` in its module map. Three warnings are harmless: `-Wunterminated-string-initialization`, `futimens` on the Mac, and libtool's "has no symbols".

- The C layer includes `<mgba/flags.h>` before any other mGBA header.
- Colour is red, green, blue in the first three bytes. The fourth is junk, so set it to 255.
- Install the silent logger before `mCoreCreate`, or mGBA prints thousands of lines.
- `swift-tools-version: 6.2` or later. 6.0 doesn't know `.v26`.
- `.binaryTarget(path: "../build/CartridgeCore.xcframework")` works from outside the package folder.
- `git -C third_party/mgba rev-parse HEAD` gives the pinned commit. Without the submodule it gives the parent's commit instead (likely), so check that `third_party/mgba/CMakeLists.txt` exists first.
- State version is 7. Compare the game's hash, the mGBA commit and the state version ourselves: mGBA only warns.

### A5. Save rules Swift must repeat, from `mgba_ffi.rs`

1. A game under 0xC0 bytes, or one `isROM` turns down, is refused, and we close its file (331-351).
2. Loading a game clears the installed save, then resets (354-366).
3. Every reset sets the sound rates again (176-185).
4. Attaching refuses an empty save, copies it, remembers it as installed, and does **not** reset (187-205).
5. `install` is attach, then reset (471-475).
6. `save` is the chip's bytes, then whatever the installed save had beyond them. None when empty (462-469).
7. `loadState` remembers the save, restores, and if the chip's size differs, attaches the save and restores **again** (446-460).
8. `rewind` attaches the save, or clears it when there is none, then restores without a reset (477-484).
9. A state must be exactly the right length (207-210). Its buffer starts as zeros and is aligned to 8 bytes (434), because mGBA leaves unused fields unwritten.

### A6. Running the probes

- Simulator: `swift build --triple arm64-apple-ios26.0-simulator --sdk $(xcrun --sdk iphonesimulator --show-sdk-path) --product moment-probe`, then `xcrun simctl spawn`. The first boot takes about a minute.
- Rust on Intel needs `rustup target add x86_64-apple-darwin`, which isn't installed. Until it is, that cell reads `not run`.
- A test game must leave 0xC4 to 0xC9 free. Loading a state clears them.

## Part B. The app and its tools

Everything here ran in the iOS 27.2 simulator on this Mac unless it says otherwise. Nothing has run on iOS 26 or on a real iPhone.

### B1. The project

- A hand-written `project.pbxproj` of 36 lines works: `objectVersion` 77, file-system-synchronised groups, an app target, a UI test target, the local package, and an `.xcconfig` with `#include? "Signing.local.xcconfig"`. The team is picked up when that file exists, and the build works without it.
- `CADisableMinimumFrameDurationOnPhone` as an `INFOPLIST_KEY_…` setting is **silently dropped**. Put it in a small `Info.plist` outside the synchronised folder and set `INFOPLIST_FILE`.
- `SWIFT_DEFAULT_ACTOR_ISOLATION = MainActor` goes on the app target only. Set for the whole project, it breaks `XCTestCase`. Test classes stay nonisolated, with `@MainActor` methods.
- `@Observable` fails with several variables on one `var` line.
- An unsigned iPhone build: `xcodebuild build -configuration Release -destination 'generic/platform=iOS' CODE_SIGNING_ALLOWED=NO`.
- Run one `xcodebuild` at a time for each simulator and DerivedData folder. A second one breaks the first.

### B2. Shaders (checked)

`.metal` files can't be compiled on this Mac: `cannot execute tool 'metal' due to missing Metal Toolchain`. Runners may lack it too. So a shader is a **text file in `CartridgeKit`**, named `….metal.txt`, compiled when the app starts with `makeLibrary(source:)`. A plain `.metal` in the package makes `swift build` try to compile it.

This also lets `swift test` draw on the Mac without a screen and compare pictures. The cost: a mistake in a shader shows up in tests, not in the build. How long compiling takes at launch is **not measured**, so do it off the main thread and time it.

Drawing without a screen gave the same bytes in every run on one Mac. Other graphics chips are not proven, so compare with a tolerance, never by hash.

### B3. Drawing and threads

`CAMetalDisplayLink` works under Swift 6 on a thread of its own with its own run loop. The class is `nonisolated final class …: NSObject, CAMetalDisplayLinkDelegate, @unchecked Sendable`, with `Atomic` values for anything the screen reads.

### B4. Sound

- The block given to `AVAudioSourceNode` must start `{ @Sendable _, _, count, list in`. Without `@Sendable`, one made in a `@MainActor` function compiles and then **crashes** on the audio thread.
- `swift test --sanitize=thread` is required for the ring. With the wrong memory order on purpose, the ring's own test still passed, and only the thread checker caught it.

### B5. Controllers

- `GCVirtualController` connects in the simulator, posts connect and disconnect, and fires value handlers. Use it for `ControllerWatcher`'s UI test.
- `withExtendedGamepad()` stores values but never fires a handler and posts no connection.
- A controller named "Gamepad" can stay listed after it leaves. Never decide "attached" from `controllers().count`.
- `app.typeKey` reaches `GCKeyboard`.

### B6. Leaving, swipes and files

- Leaving gives `inactive`, then `background`. Save on `active` to `inactive`. Launch also starts `inactive`, so ignore the first.
- Use `defersSystemGestures(on:)` **without** hiding the system overlays. With both, an upward swipe left the app 4 times out of 4. With deferral alone, 0 of 4.
- Read file protection back through `URLResourceValues.fileProtection`. `attributesOfItem` gives nothing.
- The simulator has no haptics: `supportsHaptics` is false and `CHHapticEngine()` throws. Treat that as normal.

### B7. What UI tests can and can't do

They can hold one finger, drag then hold, tap or pinch with two, go Home and back, rotate, and run Apple's accessibility audit.

They **can't** place two fingers separately, or read anything while a press is held, because `press` blocks. So these are package tests: two fingers on different keys, sliding from A to B with the D-pad held, haptic counts, and pacing at 30 and 120 Hz. A UI test can only read what the app wrote down.

**Only on a real iPhone:** the feel of haptics and edge swipes, real controllers, 120 Hz, speed and drawing time, Low Power Mode, heat, calls, and files while locked.

### B8. GitHub's Macs (from their published lists, no job run)

| Label | Xcode | iPhone 18 Pro simulator |
| --- | --- | --- |
| `macos-latest`, which is macOS 26 | 26.6 | No |
| `xcode-27` | 27.1, and a 27.3 candidate | Yes |

The package and the proof run on `macos-latest`. Take a simulator's name from a variable. These runners queue often and are sometimes never given out, so a full local run counts as proof when that happens, and the pull request says so.

## Part C. The desktop code being ported

Paths: `C` is `src/emulator/controller`, `U` is `src/ui`, `I` is `src/input`.

### C1. What goes where

| Desktop file | What it holds | On iPhone |
| --- | --- | --- |
| `U/springs.ts` | `stepSpring(state, target, spring, dt, reduced)` | Port first. Shared numbers |
| `U/schemes.ts` | Eight schemes, worked out from a hue | Shared numbers only. No colour maths in Swift |
| `C/axis.ts` | One moving value: `place`, `kick`, `step`, `moving` | Port |
| `C/motion.ts` | Keys, light pulses, tilt, lift, landing, the crossing line | Port, without the agent's side, sheets or dragging |
| `C/layout.ts` | Key shapes, traces, the camera, `toScene` | Port the maths. The sizes are new |
| `C/controllerShader.ts`, `C/shaders/controller.frag` | The controller's picture | Port |
| `C/glyphs.ts` | Marks on the keys, drawn to a canvas | Ship as one picture made on the desktop |
| `C/flatController.ts` | The plain version | Port |
| `C/sharpness.ts` | Lowers the drawn size while frames are slow | Port |
| `U/cartridge/CartridgeDock.tsx`, `dockShader.ts`, `shaders/dock.frag` | The dock, back and front | Port |
| `U/cartridge/CartridgeObject.tsx`, `U/cast/shaders/cast.frag` | The cartridge | Port |
| `I/types.ts`, `profiles.ts`, `gamepad.ts`, `controlsModel.ts` | Key bits, defaults, dead zone, clashes | Port the rules |
| `C/sheets.ts`, `C/agentWork.ts` | The agent's side | Not in this plan |

### C2. Sizes can't be reused (checked)

The desktop picture is 4.36 units wide. At 393 points that is 90 points a unit, so A is 25 points across and Select 17 × 10. Everything must be at least 44. The body size, trace lanes, dock and shoulders are fixed numbers inside `controller.frag`, so the iPhone needs its own layout **and** its own uniforms for them. `controller.frag` cannot be used unchanged, even in the mock-up.

Touch areas must match what is drawn, so they go through the same tilted camera as `toScene` (`C/layout.ts:76`).

### C3. The whole controller redraws while anything moves (checked)

`C/PlayController.tsx:118-150`. A press tilts the body, lights the stone and moves shadows, so drawing only the keys over a saved picture is wrong. What the desktop does, and the iPhone copies:

- While moving: draw everything at a lower size, and mix each new frame half and half with the last one.
- At rest: mix 12 more frames at full size, each shifted by under a pixel, with weight `1 / (still + 1)`. Then stop drawing.
- After a size change, or when it is stale: replace the picture outright.

### C4. The controller's shader

Settings that change with size: `u_size`, `u_half` 2.18, `u_key[11]` (x, y, half width, half height), `u_trace[10]` (corner x, key).

Colours: `u_film`, `u_body`, `u_deep` are linear sRGB, 0 to 1. `u_metal` is the fixed set, not the scheme's own: copper (.78, .36, .19), gold (.86, .58, .22), silver (.60, .68, .78).

Each frame:

| Name | Meaning |
| --- | --- |
| `u_jitter` | Halton (2, 3) minus .5, repeating after 32 |
| `u_still` | 1 with Reduce Motion |
| `u_turn` | Column-major `[cy, sx·sy, −cx·sy, 0, cx, sx, sy, −sx·cy, cx·cy]` |
| `u_place` | (.8, 0, lift). The .8 makes room for the dock, so it is new on iPhone |
| `u_keyLook[11]` | Sink × .052, glow 0 to 1, angle, corner |
| `u_dye`, `u_edge` | The crossing line. For a person playing: (−1.42, 1.42) and (0, 0) |
| `u_pulse[50]` | Age, pressed, level at release, agent. Five a key, newest first, empty is (−1, 0, 0, 0) |
| `u_sheet[3]`, `u_sheetFade` | The agent's suggestions. Leave out |

Camera: `uv = (position + jitter − size / 2) / (size.x / 2)`, y up, tilt .40, eye 9 away and .085 up. The march takes 64 steps. `SUN` is (−.1277, .6011, .7890), 12° off vertical in the plane of the picture; `LEAN`, the tangent of 10°, is what shapes and slants use. Copy both.

### C5. The dock and cartridge are two more shaders (checked)

They are drawn in three layers over the controller: the dock's back, the cartridge, the dock's front. The first plan left them out. `dock.frag` is 77 lines, `cast.frag` 162, `controller.frag` 301.

- **Dock:** `u_size` in points, 260k × 90k; `u_k` is width / 192; `u_px` is 1 / (k × screen scale); `u_seat` runs 1 to 2; `u_on = clamp(seat − 1)`; `u_near = clamp(.6 × seat)`; `u_front` is 0 or 1.
- **Cartridge:** use the `u_shape = 1` path. The stage is 260k × 196k with its floor at 148k, clipped below. Centre y is floor − (60 − 17(seat − 1))k. It takes up to six ridge colours, `live = seat − 1`, and a 120s × 80s picture.
- Both give colour already multiplied by alpha. The controller's alpha is always 1.

### C6. Traps when moving to Metal

- A fragment's position starts at the **top** in Metal and the bottom in WebGL. Flip y in the controller. The dock and cartridge already start at the top, so use the position divided by the screen scale.
- Shaders are text files, as B2 says.
- The shader's output is already display-encoded. Draw into `bgra8Unorm`, never the `_srgb` kind, and tag the layer as sRGB.
- Mixing frames needs a texture of our own. The screen's picture isn't kept between frames.
- Use `float`, not `half`.
- `smoothstep` with its edges reversed is used widely and isn't defined in Metal. Write one helper.
- `pow` of a negative number must be guarded, with fast maths on.
- An array of `float3` takes 16 bytes an item.
- The marks picture is 690 × 360, covering 2.3 × 1.2 units: red is key marks, green a person, blue a robot. Row 0 is the top, and the uv is not flipped.

### C7. Motion numbers

| What | Value |
| --- | --- |
| Springs, frequency and damping | press 40.25, .69 · arrive 29.25, .835 · land 26.75, .795 · settle 13.25, .93 |
| Longest step; settled under | 0.05 s from the screen loop; 1e-4 |
| Glow | Up with time constant .022 s, down .075 s, snaps to 0 under .002 |
| Light | 6.5 units a second; longest trace 4.2; afterglow .5 |
| Pulse brightness | Pressed: .34 + .66·e^(−age/.1), with a 20 ms ramp. Released: from · e^(−age/.055) |
| Lean | Pitch −clamp(Σy, ±.5) × .03. Yaw clamp(Σx, ±1.1) × .021 |
| Landing | Armed above .12, lands below .012, hit at most 3.2, rebound .2, dock .62 |
| Which spring | Sink: press. Lift, tilt, dock: land. Dip: press. Crossing line: settle |
| Shortest press shown | 80 ms (`C/PlayController.tsx:27`) |

A glow takes about 470 ms to reach exactly zero, so a test must name a level, such as under .05 by 300 ms.

**New on iPhone, with no desktop source:** a real controller attaching, and pulling the cartridge down past 60% to seat it. Seat is `1 + sunk`.

### C8. Input rules

- Bits: A 0, B 1, Select 2, Start 3, Right 4, Left 5, Up 6, Down 7, R 8, L 9 (`I/types.ts:2`, `src-tauri/src/emulator/core.rs:9-18`).
- Dead zone .35 on each axis, and it must be passed, not met. The stick and D-pad join together.
- GameController's stick is positive **up**. The web's is negative up.
- The desktop has no defaults for fast, tray or load version, so `controller-defaults.json` is where they are decided.
- The desktop ignores an unknown saved action and keeps the rest. Swift's decoder throws by default, so read actions as text first.
- The desktop uses the first controller. The iPhone uses the newest, on purpose.
- The desktop doesn't pause when a controller leaves. The iPhone does, on purpose.
- A quick tap must reach the game: the desktop holds a screen press for at least 80 ms.

### C9. Work in progress elsewhere

`khallil/map-flow-*` branches change `fixtures/practice/mod.rs` by one line. Nothing else overlaps this plan (checked against `origin/main` at `9aee3a4`).
