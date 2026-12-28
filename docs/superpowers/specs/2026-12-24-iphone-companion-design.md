# Play, judge and approve from an iPhone

Date: 2026-12-24. Status: approved by Khallil.

Items marked **(call)** were decided by the author of this document, not by Khallil.

## Intent

Cartridge's loop is: ask for a change, approve it, play it, ask again. Today all of it happens at the desk. This adds an iPhone app that plays each new version as soon as it is approved, and lets you send the next request and approve the answer without going back to the desk.

What Khallil asked for, in order:

1. A mobile app, as an IPA, to properly test the development loop, iterate and play games.
2. Complete specs, and an immersive, seamless link between the desktop app and the phone.
3. The phone plays **and** approves changes, not only plays.
4. It works with plug-in controllers as well as on-screen controls.
5. It is well designed, high quality, with motion as good as the desktop app's.
6. It works away from home Wi-Fi, with the computer left running, or an old MacBook used as the one that stays on.

## What success looks like

You are on the sofa with a controller clipped to your phone. The game is running. A fight is too easy, so you press one button and the game pauses. You say "give this one two more moves" and send it with a picture of the screen. You keep playing. A clear sheet slides out of the cartridge: the agent has a suggestion. You read before and after, and approve. Colour fills the sheet, the cartridge lifts, you press it in, and the new version is running with your save. You never touched the desktop.

## Goals

- Play the newest approved version on the phone, from the phone's own emulator, with your save.
- Move a running game between desktop and phone at the exact moment you left it.
- Write a note to the agent from inside the game, with a picture of it.
- See suggestions as before and after, and approve, reject or undo.
- On-screen controls and plug-in controllers are equals. Everything can be done with either.
- The whole loop works from anywhere the phone has internet, as long as your computer is on.
- Keep playing with no connection. Catch up when it returns.
- The same materials, springs and wording as the desktop app.

## Non-goals

- A server of ours, or opening a port on your router. **(call)**
- Keeping the same project in step on two computers. **(call)**
- Editing records, maps or bytes by hand on the phone. **(call)**
- Streaming the picture between the two devices. **(call)**
- An agent pressing buttons in the phone's game. **(call)**
- Adding games to the synced desktop library from the phone. Local `.gba` import is supported for standalone play and testing; the desktop remains the synced library. **(call)**
- Alerts while the app is closed. Those need an Apple push server. **(call)**
- The App Store, Android, and an iPad layout. **(call)**

## Anti-goals

It has failed, even if it works, when:

- A press feels late, or a thumb slides and the game misses it.
- You lose progress because both devices saved.
- Something is approved that you didn't see, or that you pressed by accident while playing.
- Anyone else on the Wi-Fi, or on the internet, can read a game or approve a change.
- You have to pair, type an address or copy a file more than once.
- It looks like a different product from the desktop app.

## Constraints

- Only `src-tauri/src/runtime/` changes project state. The phone sends requests and never writes a ROM.
- The app and the link know nothing about any particular game. Suggestions arrive as display data made by the runtime.
- No retail ROMs, saves or art in the repository. Everything can be tested with made-up games.
- Today the desktop listens on `127.0.0.1` only, a rule [ADR-0007](../../adrs/ADR-0007-in-app-agent-chat-and-onboarding.md) keeps from ADR-0005. Opening it to the network changes a trust boundary. The agent connection itself stays on `127.0.0.1`.
- [ADR-0013](../../adrs/ADR-0013-player-owned-input-lease.md) stands: agents press buttons only when lent the controls.
- [ADR-0009](../../adrs/ADR-0009-battery-save-files.md) is amended, not replaced: a project still has one current save, written by the runtime. New: a save that lost out is kept beside it, and can be exported.
- [ADR-0004](../../adrs/ADR-0004-in-process-libmgba-zero-json-media.md) stands: a save state never loads into a different version.
- The look follows `docs/design-language.md`. New rules go in that document first.

**Three decision records come before code,** accepted 2026-12-24: [ADR-0018](../../adrs/ADR-0018-native-iphone-app-with-its-own-emulator.md), the native iPhone app; [ADR-0019](../../adrs/ADR-0019-paired-phone-over-private-networks.md), the paired phone as a trusted caller; and [ADR-0020](../../adrs/ADR-0020-one-device-holds-a-projects-game.md), one device at a time for a project's game.

## Approaches

| Way | Trade-off |
| --- | --- |
| **A. Native SwiftUI and Metal app with its own mGBA** (picked by the author, shown to Khallil) **(call)** | No network in the way of a press, real haptics and controllers, plays offline. The most work: the controller look is redrawn in Metal, and saves need a rule |
| B. The phone shows the desktop's game | Smallest build and one save. Every press crosses Wi-Fi twice, the desktop must stay on, and it can't show how the game feels on a phone |
| C. The desktop app built for iOS with Tauri | Reuses the most code. Touch, haptics and controllers through a web view are the weakest part, and they are the point |

**Checked:** the pinned mGBA source (0.10.5) compiles for iPhone and for the simulator with the desktop's main flags. It has not been run there yet.

## One cartridge, in one place

This is the idea the rest hangs on. The design language says there is one cartridge and never a second one. So a project's running game is either in the desktop's dock or in the phone's. The device holding it is the only one that plays it and the only one that writes its save.

| Action | What happens |
| --- | --- |
| **Carry to iPhone**, or **Bring here** on the phone | The holder pauses and sends its save and its exact moment. The other loads both, confirms, and becomes the holder. The game continues on the same frame |
| **Bring back**, or **Carry to desktop** on the phone | The same, the other way |
| Picking a game on the phone's shelf | The same as **Bring here**. The phone can hold several games, but plays one at a time |
| The holder can't be reached | You can still play. The app says when it last received a save, and asks before it continues from there. This works the same on either device |
| Both devices then have new progress | Nothing is overwritten. You see both, with the time and a picture of each, and pick one. The other is kept until you delete it |

- Progress saved on the phone reaches the desktop within two seconds, as the desktop does for its own.
- An exact moment moves only when both sides report the same game SHA-256, the same mGBA source commit and the same mGBA saved-state version. Otherwise only the save moves, and the app says the game will start from its title screen.
- **An interrupted handover never leaves you stuck.** Until the other side confirms, the game stays paused where it was, with a **Keep playing here** button. If the very last confirmation is lost, both sides may think they hold it. That is found on the next connection and handled as "both have new progress". **(call)**
- With several phones, the desktop is always in the middle. A game moves from one phone to the other through it. **(call)**

**Agents keep working while you play on the phone.** The desktop then holds a test copy: the newest save the phone sent, in any version. Agents may load versions, run test scripts and take pictures there, so they can check a change before suggesting it. The copy never writes your save, and it goes when the game comes back. ADR-0013 still applies to pressing buttons. The desktop's screen says it is a test copy. **(call)**

## Getting a new version

1. A change is approved on either device. The desktop tells the phone the new version's number and SHA-256.
2. The phone says which version it has. The desktop compares the two and sends only the bytes that differ. A typical edit is under a kilobyte. **(call)**
3. A game the phone has never had is sent whole, in 64 KiB blocks, each with its own SHA-256. An interrupted download carries on from the last good block. The same is used when the difference is over 1 MB. **(call)**
   Either way, the phone checks the SHA-256 of the whole game before it can be loaded. If it doesn't match, it is thrown away and fetched whole, once.
4. The cartridge lifts in its dock: a newer version is ready. Nothing loads by itself.
5. You press the cartridge, pull it down, or press the controller's button for it. It seats, and the new version runs with your save.

Before loading, the app says how long ago you last saved in the game, because a new version starts from that save.

There are two ways back, and they are named differently because they do different things. **(call)**

| Button | What it does |
| --- | --- |
| **Look at version 8 again** | Plays the old version from the moment you left it, on this phone only. The screen says you are looking back. Nothing you do there is saved, and it can't be carried. One press returns you to the newest version, where you were |
| **Restore version 8** | The desktop's own restore. Version 8 is saved again as the newest version. It needs a connection and permission to approve |

**Why not BPS patches,** which Cartridge can already make? Measured with today's encoder on made-up 16 and 32 MB games: three small edits gave a 50-byte patch but took 0.2 to 0.8 seconds to make, most of the one-second target. Comparing the two versions directly needs no search and no patch reader on the phone. BPS helps when content shifts, but 16 inserted bytes still gave a patch of 2.5 to 6 MB and took 4 to 5 seconds. Cartridge's own edits don't shift content. An imported patch can, and then the whole game is sent. Look again if source-backed projects ([ADR-0011](../../adrs/ADR-0011-optional-source-backed-gba-workspaces.md)) are built.

Target: from approval to "ready" on the phone in under one second on home Wi-Fi, for an edit to a 16 MB game the phone already has.

## The link

**Pairing, once.** On the desktop choose **Connect iPhone**. It shows a QR code for two minutes, usable once. Scan it with the app. The phone shows the computer's name and asks **Connect**. Both sides play the same short moment, and it is done. A pairing link does the same job in the simulator, which has no camera.

**After that, nothing.** The phone finds the computer by itself whenever both apps are open, at home or away. A small light in the phone's dock is on while they are connected. No screens, no reconnect button.

| Part | Decision |
| --- | --- |
| Finding each other | At home, Bonjour, then the last addresses that worked. Away, the computer's private address: see [Away from home](#away-from-home) |
| Channel | One WebSocket over TLS 1.3. JSON for messages, binary for game blocks, saves and moments **(call)** |
| The QR code | The computer's addresses, the SHA-256 of its certificate, and a random 128-bit pairing secret. The secret works once, for two minutes. The first success, or five wrong tries, ends pairing. Phones that are already paired stay connected |
| The phone trusts the computer | It accepts only the certificate whose SHA-256 was in the QR code |
| The computer trusts the phone | On pairing it gives the phone a random 256-bit key, kept in the phone's Keychain. The desktop stores only its hash **(call)** |
| Listening | Off until the first phone is paired, or while the QR code shows. Off again when the last phone is removed. Every caller's address is checked before encryption starts: see [Who may connect](#who-may-connect) |
| Versions | The first message carries a protocol number. If they differ, both sides say which app to update |
| Shared contract | Example messages in `fixtures/phone-link/`, read by the Rust and the Swift tests, so the two can't drift |

### Who may connect

Only these addresses, and everything else is dropped before the TLS handshake:

| Kind | Addresses |
| --- | --- |
| Home network | `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `fc00::/7`, `fe80::/10` |
| Tailscale | `100.64.0.0/10` and `fd7a:115c:a1e0::/48`, and only when the call arrives at the computer's own Tailscale address. Internet providers use the first range too |
| This computer | `127.0.0.1` and `::1`, for the simulator and tests |

IPv4 addresses written as IPv6 are converted before the check. The computer only announces addresses from this list, because a home network can also hand out public IPv6 ones. This is a second lock. The certificate and the phone's key are the first.

**What a phone may do.** The desktop keeps a list of allowed requests. Anything not on it is refused.

| Allowed | Not allowed |
| --- | --- |
| Read projects, versions, suggestions and events | Delete, rename or import a project |
| Fetch a version of a game | Export files or patches |
| Hand the game over, send a save or a moment | Read or change agent keys and settings |
| Send a note to the agent, stop its turn | Add or remove phones |
| Approve, reject, undo, if this phone **can approve** | Anything an agent's tool offers that isn't listed here |

The desktop lists paired phones, each with **Can approve changes** (on by default, since that is what was asked for) and **Remove**, which works at once. Agents can't see, add or change phones. Approvals made on a phone say so in the history.

## Away from home

| Way | Trade-off |
| --- | --- |
| **Tailscale, a private network between your own devices** (picked by the author) **(call)** | You install it once on the computer and the phone and sign in to both. No open ports, no server of ours, and Cartridge's own link and pairing work over it unchanged. It takes the phone's VPN slot, and its free plan is for non-commercial use |
| Connect the two apps directly with a library such as iroh | Nothing else to install. A large new dependency on both sides, and it leans on someone else's public relay when a direct path fails, with limits we couldn't confirm |
| Open a port on the router | Puts Cartridge on the public internet. Ruled out |

The connection code is one replaceable part, so iroh can take over later without touching the rest. That becomes the better choice if other people use the app.

- Cartridge doesn't install or control Tailscale. If it is running on the computer, the pairing code includes that address too, and phones that are already paired learn it on their next connection at home.
- If the phone can't reach the computer, the app says which it is, as far as it can tell: no internet, Tailscale is off on this phone, or the computer isn't answering.
- The phone moves between Wi-Fi and mobile data without asking you to do anything. A download carries on from the last finished block.
- On mobile data, a whole game shows its size and asks first. New versions of a game you have are small and don't ask. **(call)**
- The speed targets below for "ready" and "carry" are for home Wi-Fi. Away, both show real progress when they take over a second. Playing is never slower, because the game runs on the phone.

### The computer that stays on

One computer is home. It holds the projects, runs the built-in agent and answers the phone. It can be your main Mac or an old MacBook. **(call)**

- **Stay available** is a switch beside the paired phones. With it on, Cartridge starts when you log in, keeps running with its window closed, shows a small menu bar mark, and stops the Mac sleeping by itself while on power.
- A closed MacBook lid can still put it to sleep. The app says to leave the lid open. The screen may turn off.
- Agent keys live in that computer's keychain, so set the agent up there. An outside agent such as Claude Code must run on that computer too, because the agent connection stays on `127.0.0.1`.
- Projects on another Mac are separate. Cartridge doesn't move or merge them.
- The old MacBook must run macOS 13 or later for current Tailscale. If it has an Intel chip, Cartridge needs an Intel build, and carrying an exact moment between Intel and iPhone has to be proven like the rest. If it fails, that pair carries saves only.

## The screens

There are three places: the shelf, the game and the tray.

### The game, upright

```
┌──────────────────────────────┐
│                              │
│          the game            │
│         full width           │
│                              │
├──────────────────────────────┤
│         ╭──────────╮      •  │  the cartridge in its dock,
│         │ cartridge│         │  and the connection light
│         ╰──┬┬┬┬┬┬──╯         │
│  ╭ L ╮     ││││││     ╭ R ╮  │  traces, one per button
│             ( ≡ )            │  round key opens the tray
│    ▲                    (A)  │
│  ◀   ▶              (B)      │
│    ▼                         │
│           −     +            │
└──────────────────────────────┘
```

The lower half is not a picture of a controller. It **is** the desktop's controller, cast in the project's colour, at the size of your hands. A held key sinks and fills with light, and the light runs up its trace to the cartridge. On the desktop the round key swaps player and agent. Here it opens the tray, and it shows the tray's mark instead. **(call)**

### The game, sideways

The game is as tall as the screen allows, with the D-pad on the left and A and B on the right, in the space beside it. L and R sit in the top corners. The cartridge shrinks to its small form in a corner.

### With a controller attached

The on-screen keys sink into the stone and are gone, and the game takes the space. Upright it is already full width, so it moves to the middle. Sideways it fills the height of the screen with nothing over it. Touch the screen and the cartridge and round key show for three seconds. **(call)**

### The tray

The round key pauses the game and slides the tray up from the bottom. It holds what the loop needs and nothing else:

```
┌──────────────────────────────┐
│  [picture]  Say what to      │  a note, typed or dictated
│  of now     change…       ➤  │
│ ──────────────────────────── │
│  ◇ The agent suggests        │  clear until approved
│    Moves   2  →  4           │
│    [ Reject ]   [ Approve ]  │
│ ──────────────────────────── │
│  Version 8 · playing         │  undo, look back, restore
│  Speed 1× 2× 4×   Moments    │
│  Carry to desktop   Controls │
└──────────────────────────────┘
```

- **A note** goes to the built-in agent chat, with the version number and, unless you remove it, the picture of the game. The app says the picture goes to the AI provider you chose. If that model can't read pictures, the note goes without it and the app says so.
- The note and its picture are also recorded on the project, so an outside agent such as Claude Code can read them through Cartridge's existing connection. If no built-in agent is set up, the note is still recorded and the app says which kind of agent will see it. **(call)**
- **You can keep playing while the agent works.** Its suggestion arrives as a clear sheet from the cartridge. It never covers the game or pauses it.
- **If the agent is already working,** the note waits and goes when it finishes. **Send now** stops that work first. If the desktop's chat is about another project, the app says sending will start a new chat, and asks. **(call)**
- **A suggestion** shows the same before and after as the desktop card, with the game's pictures where there are any. A long one scrolls, and Approve stays disabled until its end has been on screen. **(call)**
- **What can be approved on the phone:** changes to one or several records, restores and checkpoints. Byte changes, whole-game replacements and moves on a map show the agent's sentence and "Review on your computer", with Reject but no Approve. Any kind the phone doesn't know is treated the same way. The runtime decides which is which and builds the list of before and after values, so the phone never guesses. **(call)**
- **Approve is a hold, not a tap.** Hold it for 0.4 seconds and the 10° line crosses the sheet under your thumb. Let go early and it runs back, and nothing happens. The same hold works with a controller. Reject and undo are ordinary presses, since neither loses anything. With VoiceOver or Switch Control it is an ordinary button followed by a question.
- An out-of-date suggestion goes milky and has no Approve button.
- **Moments** are four saved spots per version, each with a picture and time. **(call)**

### The shelf

The projects on your computer, each as its own coloured cartridge lying on stone, with how many versions the phone is behind. Pick one and it travels to the dock. This is the one place more than one cartridge shows, so the design language gets a line for it. Games already on the phone play with no connection. The others say "On your computer".

### The approved look

Khallil approved the moving mock-up on 2026-12-24, with one change: the round key moved to the exact middle. Whether it was seen on a real iPhone is not recorded. The sideways D-pad is the tightest fit, so judge that first.

On 2026-12-25 Khallil chose a smaller cartridge upright, 0.65 instead of 0.8: small, but still recognisable. The controller's top, L, R and the round key moved up with it. The other keys and the game stayed where they were.

Points from the top left, on a 393 × 852 screen. Safe edges are 59 at the top and 34 at the bottom, or 59 left and right and 21 at the bottom when sideways. Touch is the area that answers a finger.

| Part | Upright | Sideways |
| --- | --- | --- |
| Game | x 0, y 59, 393 × 262 | x 138, y 4.5, 576 × 384 |
| Dock | centre x 196.5, cartridge floor y 406.8, scale 0.65 | centre x 80, cartridge floor y 126, scale 0.4375 |
| Cartridge touch | x 132.8 to 260.2, y 328.8 to 409.4 | x 36 to 124, y 73.5 to 127.7 |
| Body | x 6 to 387, y 450.5 to 844, corner 44 | x 6 to 846, y 6 to 387, corner 44 |
| D-pad | centre 96, 658.6, half 82, dead spot 9 | centre 71.5, 316.5, half 66.5, dead spot 9 |
| Controller attached | game y 307.5, dock 162.5 with floor 660.7 and scale 0.6, round key 292.5, 640.3 | game x 131.25, y 0, 589.5 × 393 |

| Key | Upright centre | Size | Touch | Sideways centre | Size | Touch |
| --- | --- | --- | --- | --- | --- | --- |
| A | 342, 637.6 | 64 × 58.9 | 74 × 74 | 814.4, 297.5 | 55.3 × 50.9 | 65.3 × 65.3 |
| B | 268, 673.6 | 64 × 58.9 | 74 × 74 | 749.1, 333.5 | 55.3 × 50.9 | 65.3 × 65.3 |
| Select | 165.5, 794 | 46 × 29 | 60 × 44 | 102, 191.6 | 44 × 27 | 60 × 44 |
| Start | 227.5, 794 | 46 × 29 | 60 × 44 | 750, 191.6 | 44 × 27 | 60 × 44 |
| L | 74, 489.2 | 104 × 34 | 120 × 52 | 68, 44.6 | 102 × 27 | 120 × 50 |
| R | 319, 489.2 | 104 × 34 | 120 × 52 | 784, 44.6 | 102 × 27 | 120 × 50 |
| Round key | 196.5, 520.7 | 42 × 38.7 | 52 × 52 | 784, 116.7 | 40 × 36.8 | 54 × 54 |
| D-pad arrows | 53 across or 48.9 up from its centre | 51.9 × 47.8 | the D-pad | 42.6 across or 39.3 up from its centre | 41.7 × 38.4 | the D-pad |

- L and R tilt 10°, falling away from the middle.
- The round key's touch area ends where the D-pad's begins, so it sits above the D-pad and never beside it.
- A and B split halfway between them. Within 9 points of the split, one thumb presses both.
- The camera is the desktop's, 20 units back and tilted 0.4, so a key and its touch area line up.
- Other screens follow the same rules at their own size. On an upright screen that is short for its width, the dock and the top row get smaller first. If that isn't enough, everything gets narrower, the game too, in the middle between the side edges. Beside a real controller the game keeps the whole width between them.
- All 31 screen and safe-area cases checked, from 320 × 568 to 956 × 440, keep every touch area at 44 points or more with none overlapping. From 375 × 553 up, each direction of an upright D-pad has 44 as well. Among them are an iPhone Duo folded, 466 × 678 upright and 678 × 466 sideways with its 84-point camera and clock column tried on every edge, and open, 669 × 951 upright and 951 × 669 sideways. Standard candy-bar sideways iPhones keep their approved placement beside the centred island and thin Home bar; any top, deeper bottom, asymmetric or wider side safe-area inset shifts the sideways controls and game inside it. Its edges when open aren't measured yet, so several sets are tried.
- Turning the phone releases every key.

## Controls

### On screen

- A key acts on touch down. Nothing waits to see if it is a tap or a drag.
- Slide from one D-pad direction to another, or between A and B, without lifting. One thumb between A and B presses both.
- The D-pad gives eight directions from the angle to its middle, with a small dead spot in the centre. It keeps following a thumb that strays off it.
- Touch areas are larger than the drawn keys, never under 44 points, and never overlap.
- Up to five fingers count at once. A cancelled touch, a phone call or leaving the app releases every key.
- Each press gives a light tap, and each release a softer one, through Core Haptics. The cartridge gives a firm knock as it seats. What happens at once gives one tap, the firmest. It can be turned off.
- Nothing is felt when a pause, a call, a turn of the phone or a question lets go of a key, or beside a real controller. The key that plays on after a pause is felt going down and not coming up. A press never waits for a tap: the game has its keys first, and the taps are played from a queue of their own. One that waited over 50 ms, while the engine started, isn't played.
- Edge swipes for the Home screen and Control Centre need a second swipe while playing.
- Size and height can be set, so small and large hands both reach. Upright and sideways are remembered apart.
- The two controls offer only what differs on this screen. A D-pad direction, a third of the pad, never gets under 44 points, or under its approved size where that is smaller. So sideways most phones can only grow. The height row stays while the size changes. When the size chosen leaves no room to move the keys, it is disabled and says "Smaller keys leave room to move them." Where no size leaves room, there is no height row.
- Sideways, keys that are made larger or moved up stay clear of the Dynamic Island, whichever way round the phone is held. A notch is longer, and A is beside it even as approved.
- They are set on the Controls screen, opened from the paused screen or by pressing the controller's tray button again there. It lies over the game's picture, so the keys stay in view, and takes the whole screen at accessibility text sizes. The game waits while it is open, and Done goes back to the paused screen. By controller: up and down move an outline, left and right change a value, A presses and B goes back. Beside a controller it fills the screen and lists what each button does, and there is no size or height to set.
- **Changing a button:** choose its row and press the one you want within five seconds. A button already in use swaps with it, and the screen says what moved. Xbox order is a switch for which of the right and bottom buttons are A and B. A job can end with no button when the controller lacks one to swap back, but A and B never do. When the controller in use lacks the button chosen for A or B, that one borrows a free button for as long as the controller is attached, and Controls says so. What is borrowed is never saved, so no choice is lost. A change by hand saves only that change. Reset gives this kind of controller its own buttons back.
- A settings file that gave nothing is said on the screen until a change is kept.
- These choices, haptics and what each kind of controller's buttons do are kept in `controls.json`, apart from every game's files. A file this version can't fully read, or couldn't read when the app opened, is set aside under another name before the first change, never deleted.

### Plug-in and Bluetooth controllers

Anything iOS supports as an extended game controller: ones that clip to the phone by USB-C, Xbox, PlayStation and Nintendo controllers, and keyboards.

- Defaults match the desktop: the right face button is A and the bottom one is B, with a switch for the Xbox order. D-pad and left stick both move.
- Three extras the desktop doesn't have by default: **right trigger** held runs the game fast, **left trigger** opens the tray, **right stick pressed** loads a waiting version. **(call)**
- Every button can be changed, by pressing the one you want. Choices are remembered per kind of controller.
- Button marks in the app match the attached controller, including any buttons you swapped in iOS Settings.
- The controller's Home button is never needed. iOS may keep it for itself.
- Attach one and it works at once. Pull it out and the game pauses, every key is released, and the on-screen keys rise.
- The whole app works from the controller: shelf, tray, notes by dictation, approve, settings. A clear focus mark shows where you are.
- **No accidental approvals.** Opening the tray ignores every button until all are released. Focus never starts on Approve, and approving is a hold.
- Controller rumble is not used, since GBA games in this version don't ask for it. **(call)**

## Motion and feel

The four desktop springs are used with the same numbers, tested against the same fixture. The same six laws apply: it says something, never makes you wait, one big movement at a time, catches up, can be caught, and words say it too.

| Moment | What you see and feel |
| --- | --- |
| Press | The key sinks (Press), fills with light, and light runs to the cartridge. A light tap |
| Suggestion arrives | A clear sheet slides out of the cartridge (Arrive). One soft tap. The game is untouched |
| Approve | As you hold, one 10° line crosses the sheet and colour follows it. Finish and it is approved (Settle). It goes in, a ridge is added, the cartridge lifts (Land). A tap as it lands |
| Load the new version | You can pull the cartridge down with your thumb and feel it catch. It seats, latches slide, the dock's lights come on (Land). A firm knock |
| **Carry** | On the desktop the cartridge rises out of its dock and leaves by the top. On the phone it drops in from the top and seats, and the game continues. Both start from the same message, so they read as one movement |
| Controller attached | Keys sink into the stone, then the game grows (Settle). Pulled out: keys rise (Land) |
| Tray | Follows your finger. Let go anywhere and it keeps your speed |

- Nothing moves while idle, and nothing ever moves over the running game.
- With Reduce Motion on, everything goes straight to its end state. With haptics off, nothing is lost.
- The controller, dock and cartridge are drawn in Metal with the desktop shader's shapes, light and materials. If the picture can't be drawn, a flat version shows the same states.
- Only the dark theme, as on the desktop. **(call)**

## Keeping sound and picture together

This is a requirement, not left to the builder. Two clocks that run freely drift apart until the sound breaks up.

- **The screen sets the pace at normal speed.** One game frame for each 1/60 second, so every second refresh at 120 Hz. The game runs 0.46% fast, which raises its pitch by about 8 cents, and no frame has to repeat.
- **The sound follows.** Game sound is resampled to that pace, then nudged by up to 0.5% either way to keep the sound buffer near its target. The 0.5% is on top of the 0.46%. Counted together, almost nothing would be left to correct with.
- **iOS doesn't promise a refresh rate.** It can drop in Low Power Mode or when the phone is hot. Then the sound sets the pace, and the screen shows the newest frame.
- Sound code never waits, locks or allocates memory on the audio thread.
- After a call, a headphone change or a new sound route, both start again from an empty buffer.

## Leaving the app

- As soon as iOS says the app is no longer in front, the game pauses, every key is released, and the save and moment are written to the phone. That is before the app reaches the background.
- Then the app asks iOS for a little more time and sends the newest save to the desktop. It is allowed to fail: the copy on the phone is already safe and goes on the next connection.
- Nothing depends on that extra time being granted.

## Accessibility

VoiceOver names every control and reads suggestions as "Moves, was 2, now 4". Text outside the drawn keys follows the system text size. State is never shown by colour alone. Every drag has a button that does the same.

- **Keys:** each is a button that says when it is held. A double tap presses it once, for 80 ms, so the game can't miss it. A double tap that stays holds it for as long. Its action, "Hold", keeps it down without a finger, and "Let go" or another double tap ends that.
- Of two opposite directions only the newest is held. A thumb on the other one goes first while it is there.
- A held key never sticks. A pause, leaving the app, Controls, the cartridge coming out, starting again, and a controller coming or going all let go of it. So does a finger that presses the key and lifts. Turning VoiceOver off lets go of every key held through it, unless Switch Control is still on, which has "Let go" too.
- **D-pad:** it takes direct touch, so a thumb slides on it as it does without VoiceOver. Its four directions are still found by name, for Voice Control, Switch Control and a keyboard too.
- **Cartridge:** a double tap asks whether to start again, or presses in one that is out. Its action pulls it out or presses it in, so nobody has to drag.
- Words over the game have at least 4.5 to 1 contrast, whatever the game shows. Buttons there are white on the body's solid teal.
- **What happens is said once:** a pause, a controller coming or going, a message, and in Controls which key waits for a button and how that ended. A message that comes back into view is not said again unless its words changed. When two happen together, they are said as one.
- VoiceOver goes to the title as Controls opens, and back to the Controls button as it closes.
- At accessibility text sizes beside a controller, news about moved buttons comes into view, and the next push goes back to the chosen row.
- Increase Contrast shows the flat controller, and so does a phone that can't draw the finished one.

## How good it has to be

Measured on a real iPhone in a release build. The simulator proves behaviour, not speed.

| What | Target |
| --- | --- |
| Touch or button to the frame that includes it being handed to the screen | Two frames or fewer at the median, three at worst |
| Frames repeated or skipped in ten minutes of play, while iOS gives 60 or 120 Hz | Fewer than 1 in 1,000 |
| Sound gaps in ten minutes of play | None |
| Graphics time per frame while keys move | Under 4 ms |
| Approval to "ready", 16 MB game already on the phone | Under 1 second |
| Carry, press to the game running on the other device | Under 1.5 seconds |
| Reconnecting after unlocking the phone | Under 1 second |

A measuring build counts these while the game plays, upright and sideways apart, and writes them as one line. A frame is 1/60 second. While iOS gives 60 or 120 Hz the game runs at exactly 60, so each picture is due for one or two refreshes: staying longer is a repeat, and a frame that never shows is a skip. At any other rate the game runs at 59.73 and has to repeat, so nothing is counted. An ordinary release has no meter.

## When things go wrong

| What | What you get |
| --- | --- |
| The home computer is asleep or off | The same as a dropped connection. The app says when it last answered |
| Connection drops | You keep playing. The dock light goes out. Approve says "Connect to your computer to approve". Approvals are never queued. Notes are kept and sent later, marked with the version they were about |
| Someone approved something else first | The suggestion goes milky, with why |
| A block or version is damaged | It is never loaded. The old version keeps running |
| A phone call, or you leave the app | See [Leaving the app](#leaving-the-app) |
| iOS closes the app | Next time it opens on the same moment |
| The phone is out of space | It says how much is needed and offers to remove games you haven't played lately. Never one whose save hasn't reached the desktop |
| Local network permission was refused | It says so, with a button to Settings |
| Paired phone removed | It can still play what it has. Unsent progress is kept on the phone and can be exported as a file |

## Privacy

Games and saves stay in the app's private storage, are encrypted while the phone is locked before first unlock, and are left out of iCloud and computer backups. The pairing key is in the Keychain, for this device only. Nothing goes to any server of ours. Away from home, Tailscale carries the already encrypted link and can't read it, because Cartridge encrypts it itself. A picture leaves your devices only when you send it with a note.

## Where it lives

| Part | Place |
| --- | --- |
| iPhone app and its tests | `ios/`, in Swift, with no third-party Swift packages **(call)** |
| mGBA for iPhone | Built by a script from `third_party/mgba`, using one list of flags shared with `src-tauri/build.rs` |
| The link, pairing, allowed list | `src-tauri/src/phone/`. It turns requests into runtime commands and holds no project rules |
| Added Rust libraries | `tokio-rustls` and `rcgen`, on the encryption library already in the build (`aws-lc-rs`), `mdns-sd`, and WebSockets from `axum`, already in use. Nothing new for hashing **(call)** |
| Who holds the game, and its saves | `src-tauri/src/emulator/` and `src-tauri/src/runtime/`, with files in `src-tauri/src/persistence/` |
| A phone as a caller | A new `CallerKind`, so the runtime can check and record it |
| Connect iPhone, paired phones, carry | `src/`, using kbui and the existing dock |

Needs iOS 26 or later. **(call)**

**Mac first.** The link is built and tested by the pretend phone on Mac, Windows and Linux. Finding each other is checked by hand on a Mac only. That needs a Mac app bundle for testing, which is part of step 3. Installers for other people stay with `CRT-026`. **(call)**

## Testing the loop

- **Shared examples.** Rust, TypeScript and Swift tests read the same files: messages, springs, the 10° light, the eight colour schemes, key bits and controller defaults. A change on one side fails the other.
- **Pictures.** Each controller state is compared with an approved picture, separately for desktop and phone. The two are compared by eye, since they never match pixel for pixel.
- **Same emulator.** A moment saved by the desktop core loads in the iPhone core and gives the same next 60 frames, and the other way round. The same for Intel and Apple chips. From reading mGBA's source this should pass: a moment has a fixed size and byte order, whatever the chip or build flags. If a pair fails, that pair carries saves only.
- **A pretend phone.** A Rust test client pairs, fetches, plays a note, approves and receives the next version with no iPhone. It runs on every change.
- **Sound and picture.** Ten simulated minutes with the two clocks 0.3% apart, both ways: the sound buffer never empties or fills.
- **Attacks.** Callers from public addresses and from the provider range outside Tailscale. Wrong certificate, used or expired code, wrong key, removed phone, requests not on the list, oversized and broken messages, approving without permission.
- **Handover.** Cut the connection at each step, both ways. Check that you can always keep playing somewhere, that no save is lost, and that two holders are always found and put to you.
- **Test copy.** Agents load versions and run scripts on the desktop while the phone plays, and the project's save doesn't change.
- **In the simulator.** Pairing by link, the whole loop with a made-up game, touch controls, a pretend controller made by the test, large text, Reduce Motion. The simulator can't receive a real controller and never asks for local network permission.
- **Away.** The pretend phone connects over a second address, changes address mid-download, and is refused from a public one. By hand: the whole loop on mobile data, and a night with the computer left alone.
- **On the desktop, by hand.** Finding each other from a built and signed app, because macOS asks for local network permission and skips the question for apps started from a terminal. Windows and Linux firewalls.
- **On a real iPhone, by hand.** The targets above, the local network question and refusing it, a clip-on controller, a Bluetooth controller, heat and battery over 30 minutes, and Khallil's own game.

## Getting it onto an iPhone

The simulator needs nothing more. A real iPhone needs an Apple account in Xcode, which only Khallil can add. This Mac has no signing identity today. A script makes the IPA from a team ID given when it runs, which is never committed.

| Account | What you get |
| --- | --- |
| Free | Xcode installs the app on your own iPhone. It stops opening after 7 days until installed again. No TestFlight, and no IPA for other people |
| Paid developer programme | An IPA for up to 100 registered iPhones, or TestFlight, where a build lasts 90 days |

Whether a free account can export an IPA file at all is not confirmed. Xcode can install the app either way.

## Order of work

Each step can be used by itself. Motion and accessibility are part of each step, not a step at the end.

| Step | What you can do after it |
| --- | --- |
| 1. Decide | Three decision records, the shared examples, and proof that a moment moves between the two emulators |
| 2. Play | Play a made-up game in the simulator with the finished on-screen controls and sound. Plug-in controllers work too, but trying a real one needs an iPhone with the app installed |
| 3. Connect | Pair once. Bring a game to the phone and back with its save. Every approved version appears there, ready to load |
| 4. Carry | Move a running game at its exact moment, with the full movement on both screens. Look back at old versions |
| 5. Judge | Notes with pictures, suggestions, approve, reject, undo |
| 6. Leave home | The whole loop over mobile data, with your computer or an old MacBook left running |
| 7. Finish on your phone | A signed IPA, the speed targets measured, and fixes from real play |

The app can go on a real iPhone from step 2, as soon as an Apple account is in Xcode. Earlier is better: touch, haptics, controllers and speed can only be judged there.

**The look comes first.** Step 2 opens with a moving mock-up of the game screen, the tray and the controls, for Khallil to try and change before it is built properly. **(call)**

## Left to the builder

- How the desktop shader's look is reproduced in Metal within the time limit, such as drawing the resting controller once and only the moving parts live.
- Message names and the exact JSON.
- Splitting each step into tickets and pull requests under the repository's size limit.
