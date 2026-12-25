# ADR-0020: One Device at a Time Holds a Project's Running Game

## Status
Accepted (2026-12-24)

## Context
[ADR-0009](ADR-0009-battery-save-files.md) keeps one battery save per project, written by one emulator. With the iPhone app ([ADR-0018](ADR-0018-native-iphone-app-with-its-own-emulator.md)) two emulators can play the same project, sometimes with no connection between them. The premise that could fail: people want to move one game between devices, not play two copies.

## Decision
Exactly one device is meant to hold a project's running game, and only the holder's progress becomes the project's save. When a lost connection leaves two devices with new progress, the runtime keeps both and the person picks. It never overwrites or merges them by itself.

- A handover moves the save, and the exact moment when both sides report the same game SHA-256, mGBA commit and saved-state version. Otherwise only the save moves.
- The giver stays paused, with a way to keep playing, until the receiver confirms.
- If the holder can't be reached, the other device may continue from the last save it has, after asking.
- While a phone holds the game, the desktop has a test copy that agents can load versions into and run scripts on. It never writes the project's save.
- A save that wasn't picked is kept beside the current one until the person deletes it, and can be exported.

## Options considered
- **One holder, and ask when two have progress (Chosen):** Matches "one cartridge, never a second one", and progress is never lost silently. The person sometimes has to choose.
- **The newest save wins (Rejected):** No questions. Silently destroys progress whenever a device was offline.
- **Refuse to play when the holder can't be reached (Rejected):** Never two saves. One flat battery would lock the person out of their own game.
- **A separate save on each device (Rejected):** Simple and safe. Progress never follows the person, which is the point.

## Consequences
- The save file format gains who holds it, which save it came from, and kept copies.
- `EmulatorService` needs a mode in which it can't write saves.
- If the last confirmation of a handover is lost, both devices can believe they hold the game until they reconnect. No protocol can rule that out.

## Soundness boundary
This finds two lines of progress by where each save came from. It can't tell which one the person cares about, and it can't merge them.

## Threat model
Defends against silent loss from dropped connections, crashes during a handover, and out-of-date saves arriving late. It does not defend against a paired phone that sends a bad save on purpose while it holds the game.

## Non-goals
- Merging two saves.
- Save history beyond the copies a choice leaves behind.
- Showing one device's game on the other.

## Revisit if
People are asked to choose more than rarely in normal use, or want two games of one project running on purpose.

## Adoption
Pending step 3 of the specification. Will be owned by `src-tauri/src/emulator/service.rs`, `src-tauri/src/runtime/` and `src-tauri/src/persistence/battery_saves.rs`.

## Validation
- **Planned:** Cut the connection at every step of a handover, in both directions. Check that play can always continue somewhere, no save is lost, and two holders are always found.
- **Executed:** None yet.

## Links
- Amends [ADR-0009](ADR-0009-battery-save-files.md): kept copies and save export.
- Leaves [ADR-0013](ADR-0013-player-owned-input-lease.md) unchanged: agents still need the controls to press buttons.
