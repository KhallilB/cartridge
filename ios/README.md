# Cartridge for iPhone

This says how to build and test the iPhone app, put it on your own iPhone, and measure how playing feels there.

There is no game in a released build, so it says "No games yet". Debug and measuring builds hold one small made-up game.

**Not measured yet:** how playing feels on a real iPhone. Everything up to the simulator has been followed from a clean clone. The steps under [Put it on an iPhone](#put-it-on-an-iphone) and [Measure how playing feels](#measure-how-playing-feels) have not been tried on a phone.

## What you need

- A Mac with Apple silicon and Xcode 27, opened once, with its iOS simulator installed.
- [Rust through rustup](https://rustup.rs). The repository picks its own version.
- CMake: `brew install cmake`.
- For a real iPhone: iOS 26 or later, a cable and an Apple account. A free one will do.

Run every command from the repository's own folder.

## Build the emulator

The app plays with the same emulator as the desktop, built for iPhone, the simulator and this Mac. Do this once, and again when `third_party/` or `ios/CoreShim/` changes. It says "nothing changed" when there is nothing to do.

```bash
git submodule update --init --recursive
ios/scripts/build-core.sh
```

If the Rust part later can't find `libclang`, run `brew install llvm` and `export LIBCLANG_PATH="$(brew --prefix llvm)/lib"`.

## Play it in the simulator

Pick an iPhone from `xcrun simctl list devices available` and use its name here.

```bash
PHONE_SIM="iPhone 18 Pro"
xcodebuild build -project ios/Cartridge.xcodeproj -scheme Cartridge \
  -destination "platform=iOS Simulator,name=$PHONE_SIM" -derivedDataPath ios/build/app
xcrun simctl bootstatus "$PHONE_SIM" -b
xcrun simctl install "$PHONE_SIM" ios/build/app/Build/Products/Debug-iphonesimulator/Cartridge.app
xcrun simctl launch "$PHONE_SIM" dev.cartridge.phone
open -a Simulator
```

The white dot moves with the D-pad. If you have set your own app ID, as below, use it in place of `dev.cartridge.phone`. You can also open `ios/Cartridge.xcodeproj` in Xcode and press Run.

## Run the tests

| What it checks | Command |
| --- | --- |
| Everything that needs no screen | `swift test --package-path ios/CartridgeKit` |
| Only the meter's sums | `swift test --package-path ios/CartridgeKit --filter Meter` |
| What the emulator's build refuses | `ios/scripts/build-core.sh --self-test` |
| A running game moves between desktop and iPhone | `ios/scripts/check-moments.sh` |
| A released app holds no game, meter or moment check | `ios/scripts/check-app.sh` |

To check unsafe sharing between the game's threads:

```bash
swift test --package-path ios/CartridgeKit --sanitize=thread --filter 'Pacing|Session'
```

The app's own tests play it in the simulator. All of them take about 40 minutes:

```bash
xcodebuild test -project ios/Cartridge.xcodeproj -scheme Cartridge \
  -destination "platform=iOS Simulator,name=$PHONE_SIM" -derivedDataPath ios/build/app
```

To run one, add `-only-testing:CartridgeUITests/PlayTests/testHoldingRightOnTheScreenMovesTheDot`.

`check-moments.sh` plays every build this Mac can run and leaves out the rest. For the Intel desktop too, run `rustup target add x86_64-apple-darwin` first. With `CARTRIDGE_PROBE_ALL=1` it fails if any build is left out.

## Put it on an iPhone

### Once: your Apple account

1. In Xcode, open **Settings**, then the accounts page, and add your Apple account. A free one shows a team called "Personal Team".
2. Choose that team, then **Manage Certificates**, and add an **Apple Development** certificate.
3. Read your team's ID, the ten characters after `OU=`:

   ```bash
   security find-certificate -c "Apple Development" -p | openssl x509 -noout -subject
   ```

4. Write `ios/Signing.local.xcconfig`. Git ignores it, so your ID stays on your Mac. The ID below is made up:

   ```
   DEVELOPMENT_TEAM = A1B2C3D4E5
   CARTRIDGE_APP_ID = com.example.cartridge
   ```

   No two teams can use the same app ID, so give the app one of your own.

Don't choose a team in the project's Signing page. That writes your ID into a file Git keeps.

### Once: your iPhone

1. Connect it with a cable, unlock it and trust the Mac.
2. Open **Window > Devices and Simulators** in Xcode, and wait until the iPhone is ready.
3. On the iPhone, turn on **Settings > Privacy & Security > Developer Mode**. It restarts and asks once more. If the setting isn't there, do step 2 first.

### Each time: build, install, start

`PHONE` is your iPhone's name or identifier from the list, and `APP` is your `CARTRIDGE_APP_ID`.

```bash
xcrun devicectl list devices
PHONE="My iPhone"
APP=com.example.cartridge

xcodebuild build -project ios/Cartridge.xcodeproj -scheme Cartridge -configuration Release \
  -destination 'generic/platform=iOS' -derivedDataPath ios/build/meter -allowProvisioningUpdates \
  'SWIFT_ACTIVE_COMPILATION_CONDITIONS=$(inherited) METER'
xcrun devicectl device install app --device "$PHONE" \
  ios/build/meter/Build/Products/Release-iphoneos/Cartridge.app
xcrun devicectl device process launch --device "$PHONE" --terminate-existing "$APP"
```

This is the **measuring build**: as fast as a release, with the made-up game and the meter. Without the `SWIFT_ACTIVE_COMPILATION_CONDITIONS` part you get an ordinary release, which has neither.

To play your own `.gba` game from the iPhone Files app, tap **Open a game** on the empty screen or inside **Controls**. Imported games stay in the app with their own save folders.

The first start is refused until you trust yourself. On the iPhone, open **Settings > General > VPN & Device Management**, choose your account under **Developer App** and tap **Trust**. Then start it again.

### What a free account limits

These are [Apple's limits](https://developer.apple.com/support/compare-memberships/) for a Personal Team:

- The app stops opening after 7 days. Build and install it again.
- Three apps on a phone, three devices, and ten app IDs, each for 7 days.
- No TestFlight and no App Store. Those need a paid membership.

## Measure how playing feels

Use a measuring build on a real iPhone. The simulator shows that the meter works, not how fast a phone is.

1. Play a little, then tap the round key to pause, and tap **Start measuring**.
2. Play for ten minutes. Pauses, Controls and fast play aren't counted.
3. Pause. **Copy** takes the line, and the app has saved it too:

   ```bash
   xcrun devicectl device copy from --device "$PHONE" --domain-type appDataContainer \
     --domain-identifier "$APP" --source Documents/how-playing-feels.txt --destination .
   cat how-playing-feels.txt
   ```

Do it once upright by touch, and once sideways with a controller. The line keeps the two apart.

A debug build has the meter only when started with `-measure`. Its numbers are slower than a release's.

At 60 Hz every fault shows as a repeat. So also do ten minutes with **Settings > Accessibility > Motion > Limit Frame Rate** on, and turn it off again after.

### Read the line

| In the line | What it is | Target |
| --- | --- | --- |
| `press to picture 1.6 frames, worst 2.4, of 25` | From your press to handing its picture to the screen. The first number is the middle one of 25 presses. A frame is 1/60 second | 2 or fewer, worst 3 or fewer |
| `pictures 36000`, then `repeated 10, skipped 10` | Pictures shown, whole frames they stayed too long, and frames that never showed | Repeated and skipped together, fewer than 1 in 1,000 pictures |
| `sound dry 0` | Times the speaker ran out of sound | 0 |
| `graphics game 0.15 ms`, then `controller 0.20 ms` | Graphics time for one picture of each while keys move | Under 4 ms when you add the two |

These have no target of their own, but say why playing feels as it does:

- `uneven 40`: pictures that stayed any other time than the one refresh they are due at 60 Hz, or two at 120. At 120 Hz a picture can be held three refreshes and the next only one. That isn't a repeat, but many of them look like judder.
- `asked to draw 72000 times, 3 found nothing new`: how often the screen asked for a picture, and how often a frame was due and wasn't ready. It should ask about 60 times a second at 60 Hz and 120 at 120. Far fewer means the screen asked too seldom. Many that found nothing mean the frame came just too late.
- `60 Hz 0.0 s, 120 Hz 600.0 s, other rates 0.0 s`: what iOS gave. At other rates the pictures aren't judged.
- `longest gap`: the longest time between two of the game's refreshes.
- `controller 45.5 pictures a second while moving`: read it beside `sound dry`. Fewer pictures are fine if they keep the sound going.
- `sound waiting 32 to 65 ms`: the least and the most sound held ready.
- `at 0.50 size`: how small the moving controller was drawn to keep up. `at rest` is one full, sharp picture of it.
- `Shaders`: how long the drawing code took to get ready at launch. iOS keeps a copy, so only the first start after an install shows the full time. Copy the line then, as the next pause writes over the file.
- `heat` and `Low Power Mode`, at the end: noted at the second they changed.

What the line can't tell you:

- **With a controller, the delay is longer than it says.** It starts when the iPhone hears of the press, so the time through the air is missing. `of 0` means that controller doesn't say when a button was pressed.
- **`sound dry` isn't all sound that is lost.** Sound is also dropped when too much is waiting, which `sound waiting` shows as a most of about 134 ms. The silence while iOS starts the sound again, as after a call, isn't counted.
- **`pictures 0` is no pass.** It means iOS never said when a picture came on the screen.
- The two worst graphics times may come from different moments, so don't add those.

## Check a running game on an iPhone

This makes a running game on the Mac and checks that the iPhone plays on from it exactly the same. It needs the measuring build, and `PHONE` and `APP` from above.

```bash
made=$(mktemp -d)
# cargo's build step expects dist/ to exist.
mkdir -p dist "$made/moment-check"
probe() { TZ=UTC cargo run -q -p cartridge --example moment_probe --features made-up-games -- "$@"; }
probe games "$made"
cp "$made/play-test" "$made/moment-check/game"
probe write "$made/play-test" "$made/moment-check/moment"
probe play "$made/play-test" "$made/moment-check/moment" > "$made/moment-check/played"
echo waiting > "$made/moment-check/answer"

xcrun devicectl device copy to --device "$PHONE" --domain-type appDataContainer \
  --domain-identifier "$APP" --source "$made/moment-check" --destination Documents/moment-check
xcrun devicectl device process launch --device "$PHONE" --terminate-existing "$APP" -- -check-moment
```

The iPhone shows `same` or `different`, with its own four sums below. It writes them over the word `waiting`, so this waits for a new answer and then compares it on the Mac as well:

```bash
for try in {1..30}; do
  rm -f "$made/answer"
  xcrun devicectl device copy from --quiet --device "$PHONE" --domain-type appDataContainer \
    --domain-identifier "$APP" --source Documents/moment-check/answer --destination "$made/answer" || true
  [ -s "$made/answer" ] && ! grep -qx waiting "$made/answer" && break
  sleep 2
done
cat "$made/answer"
sed 1d "$made/answer" | cmp - "$made/moment-check/played" && echo "The Mac agrees"
```

It passes only if the first line is `same` and the Mac agrees. `not saved` on the iPhone, or `waiting` here, is no answer: start it again.
