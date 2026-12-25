# ADR-0018: A Native iPhone App That Runs the Game Itself

## Status
Accepted (2026-12-24)

## Context
Playing a new version happens only at the desk. An iPhone app should play each approved version and send the next request ([specification](../superpowers/specs/2026-12-24-iphone-companion-design.md)). It must feel immediate with on-screen and plug-in controllers, and work with no connection. The premise that could fail: the pinned mGBA runs on iPhone exactly as on the desktop, so a running game can move between them.

## Decision
Add a native iPhone app in `ios/`, written in Swift with SwiftUI and Metal, that runs games in its own copy of the pinned `third_party/mgba`. Both builds read one shared list of mGBA flags. The app uses Apple's frameworks and no third-party Swift packages. It never changes a ROM: it plays versions the desktop made.

The app is a separate client, not a sidecar. The desktop app stays one binary and works without it.

## Options considered
- **Native app with its own mGBA (Chosen):** No network between a press and the game, full haptics and controller support, plays offline. Costs a second language and a second version of the controller's look.
- **Show the desktop's game on the phone (Rejected):** Smallest build and only one save. Every press crosses the network twice, and nothing works offline.
- **Build the desktop app for iOS with Tauri (Rejected):** Reuses the most code. Touch, haptics and controllers through a web view are the weakest part, and they are the point.

## Consequences
- Swift and Metal join Rust and TypeScript, with their own tests and a macOS CI job.
- The cartridge, dock and controller exist in WebGL and in Metal. Shared example files catch differences in springs, colours, light and key bits. Differences in drawing need approved pictures and a person's eye.
- Updating mGBA updates both apps, and saved moments may stop moving between old and new builds.
- A real iPhone needs an Apple account, and a free one expires the app after 7 days.

## Soundness boundary
The simulator proves behaviour, not speed, haptics, real controllers or the local network permission. Those need a real iPhone.

## Threat model
Games and saves stay in the app's private storage and out of backups. This does not defend against someone who has the unlocked phone.

## Non-goals
- Android or an iPad layout.
- The App Store.
- Editing records, maps or bytes on the phone.

## Revisit if
A moment saved on one device does not play the same next 60 frames on the other, or presses take more than three frames to reach the screen on a supported iPhone.

## Adoption
Pending step 2 of the specification.

## Validation
- **Planned:** The same moment played for 60 frames on both cores, in both directions. The specification's speed targets on a real iPhone.
- **Executed:** mGBA 0.10.5 compiles for iPhone and for the arm64 simulator with the desktop's main flags (`cmake`, 2026-12-24). The iPhone build has not been run on one. mGBA's source gives a saved moment a fixed size and byte order (`src/gba/serialize.c`). `ios/scripts/check-moments.sh` plays every build's moment in every other and fails on any difference. As a one-off on x86_64 Linux, the desktop's Rust and the iPhone's Swift gave the same pictures, state, save and sound for 60 frames, both ways, in four made-up games (2026-12-25). There the C layer and mGBA were compiled from source in place of the XCFramework, and a small SHA-256 stood in for CryptoKit. On a Mac with Apple silicon, the script ran five builds (2026-12-24): the desktop's Rust and the iPhone's Swift, each for Apple silicon and for Intel, and the Swift in an iPhone simulator. All 25 pairs gave the same pictures, state, save and sound in the four games. The simulator ran iOS 27.2, not 26, and no real iPhone was tried.

## Links
- Builds on [ADR-0001](ADR-0001-tauri-pure-rust-in-process.md), [ADR-0004](ADR-0004-in-process-libmgba-zero-json-media.md) and [ADR-0015](ADR-0015-play-controller.md).
- Goes with [ADR-0019](ADR-0019-paired-phone-over-private-networks.md) and [ADR-0020](ADR-0020-one-device-holds-a-projects-game.md).
