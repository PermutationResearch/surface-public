# Surface

Surface runs mobile UI simulations in one local Rust process. Supply a JSON element tree or a supported JSX or SwiftUI fragment, drive the session with actions, then check its accessibility tree, assertions or pixels. OptChat adds a persistent chat and a scripted ticket demo.

Three more programs are in this repository, each with its own README:

- [`rn-host`](rn-host/README.md) runs a real React Native screen, with React itself, and turns it into an app that Surface can open. It has a simulated Bluetooth radio with fake devices, and a tool that grades Surface's drawing against the same screen on a real phone. It needs Node.js 22.15 or later.
- [`social-vision`](social-vision/README.md) is a separate Mac dashboard that reads shared tabs, clips and screenshots, and drafts posts with a local model. It runs on its own port and posts nothing.
- [`phone-agent`](phone-agent/README.md) gives goals to a vision model that works on real phones through Surface. It has a saved queue of tasks, an HTTP API for customers, and asks before it sends, buys or deletes. [`scripts/cloud-phones`](scripts/cloud-phones/README.md) has an untried plan and scripts to run its phones in containers on a rented server.

## Start a server

```bash
cargo build --locked --release -p surface-cli
./target/release/surface serve --bind 127.0.0.1:8787 --apps examples/condo
```

The same commands work on Linux, macOS and Windows. On Windows the program is `target\release\surface.exe`. Each pull request check on GitHub also keeps the built program for all three for a week.

On macOS, `bash scripts/install-macos.sh` builds the CLI, installs it in `~/.local/bin` and starts the login service. Reinstalling ends running sessions. The built-in condo app is always available. The optional `--apps` directory contributes immediate regular files by stem. It skips symlinks and subdirectories.

Open [the simulators](http://127.0.0.1:8787/canvas). Copy the token from the checkout, paste it into **Local access token** and click **Connect**. On macOS `pbcopy < var/optchat/access-token` copies it, in PowerShell `Get-Content var\optchat\access-token | Set-Clipboard`, and on Linux `cat var/optchat/access-token` shows it. The token stays in the tab's session storage. Reload old tabs after an upgrade. **New simulator** opens one or many screens of an app, and can let an agent run the app's example on each. Select a screen to see its layers, leave comments for the next agent, and read under **Activity** what was done and what the agent remembers. **Control** lets you tap, scroll and type on it. Screens that agents open through the API appear by themselves.

Set `SURFACE_ASSETS` to the one folder `Image` nodes may load PNG and JPEG files from. Without it, or for a file outside it, an image paints as a labeled box.

## Real Android phones

The same page shows real phones next to the simulators: [Home](http://127.0.0.1:8787/) has both. It shows every phone and emulator that `adb` lists, running its real installed apps. Surface finds `adb` in the Android SDK by itself. Pass `--adb path/to/adb` or set `SURFACE_ADB` to use another.

- The screen is live video. Scroll or drag to move around, Ctrl and scroll to zoom.
- Select a phone to list the layers of the app on it, then click an element for its size, position and text. Sizes are in Android's dp. They describe the installed app and cannot be changed from here.
- **Control** makes clicks, drags, the wheel and the keyboard act on the phone.
- **Notes** leave a message for the agent, tied to the selected element. Its next action reply counts the open ones in `open_notes`. Notes are kept in `var/optchat/phones`.

**+ Phone** starts an emulator from an installed Android SDK, and makes it first when the name is new. The same works in a terminal, with `surface` standing for the program you built:

```bash
surface phone list
surface phone start Pixel_A --small --slim
surface phone start Lite_A --lite
surface phone slim Pixel_A --keep maps,messages
surface phone unslim Pixel_A
surface phone stop Pixel_A
```

Surface puts a small helper in `/data/local/tmp` on the phone, which reads the screen in about 30 ms. Android's own `uiautomator dump` takes two seconds, and is used when the helper cannot run. Android lets one program at a time read the screen, so other test tools can do it a minute after Surface last did. The helper's source is in `crates/surface-android/helper`, and `build.sh` there builds it again after a change.

A phone needs about 3 GB of free memory, and a new one about 4 GB the first time. Surface holds the start of one that does not fit, and starts it by itself when enough memory is free, first come first served. The page shows it as waiting, with **Cancel** beside it, and `surface phone start` stays until its turn. `--force` starts it at once. A phone that is still starting has its memory kept apart for it, so two started together do not both count the same free memory. Phones that wait are forgotten when Surface stops.

`--small`, or **Small phone** on the page, gives the phone 1.5 GB of memory instead of 2.5 GB, which takes about 0.9 GB less of the computer's. It suits one or two apps at a time, best with slim mode. A small phone keeps no saved state, which frees about 2.5 GB of disk, so every start takes about 20 seconds instead of a few. It keeps its apps and data whichever way it starts. Android 14 gets slow and ends apps with less memory than that, so Surface offers nothing smaller on that Android.

`--lite`, or **Lite phone** on the page, makes a new phone from the Android that Google builds for automated tests, and gives it 1 GB of memory. With an app open it takes about 1.6 GB of the computer's memory and 0.6 GB of disk. That Android is bare: it has no Google apps or services, no launcher, no settings app and no on-screen keyboard, so it suits an app that needs none of them. It is also built not to draw its screen, which Surface switches back on when the phone starts. A phone stays what it was made as, and a lite one starts in about 15 seconds every time. Get the image once with `sdkmanager "system-images;android-34;aosp_atd;x86_64"`, which takes 8 GB of disk shared by all lite phones.

`surface phone run` gives a test run a phone of its own. It makes a new one, runs the command after `--`, removes the phone and exits with the command's exit code:

```bash
surface phone run --small -- ./gradlew connectedAndroidTest
```

The command finds its phone in `ANDROID_SERIAL`, which `adb` and Gradle use by themselves. The phone is named `Throwaway_` and a number. It takes the same options as `start`, waits for memory in the same way, and needs as much as a new phone. Every run waits for a first start, which takes minutes on a slow disk, and Surface gives it up after 15. The command begins when the phone can keep files. Runs that go on at once each have their own phone, and start them one after another, so that each counts the memory that is really left; `--force` skips both waits.

The phone is removed however the run ends: its emulator is closed, and its apps, data, saved notes and log are deleted. When Surface itself is killed, a small program it left behind removes the phone, but the command is not stopped. After the computer went off, the next `surface phone run` or `surface serve` removes it. Surface does not start a throwaway phone again when it crashes or freezes, so the test sees that it did. One empty file, `throwaway-turn.lock`, stays in the folder of Android's phones.

Slim mode switches off up to 26 Google apps such as YouTube, Gmail and the assistant, which leaves more of the phone's memory for the app you test. An app that another installed app says it uses stays on. One that somebody opens is switched on again. Undo switches on exactly what slim mode switched off, also after a crash, because the list is kept on the phone.

An emulator that crashes or freezes is started again by itself, on the same id and with the same options, and its last app is opened. This takes half a minute to a minute. Its notes, activity and agent stay. A phone whose saved state is broken is started without it. After three restarts in ten minutes Surface leaves it off, says why, and shows a **Start again** button. An emulator you close yourself stays closed. Surface cannot restart a real phone.

Agents use the same API, with an `agent` name that the page shows beside the cursor:

```bash
curl -fsS -H "$auth" "$base/devices"
curl -fsS -H "$auth" -H 'Content-Type: application/json' -d '{"agent":"reply-check","type":"tap","query":{"contains":"Start Messaging"}}' "$base/devices/emulator-5554/actions"
```

Actions are `tap`, `long_press`, `type`, `swipe`, `scroll`, `back`, `home`, `key`, `open`, `wait` and `assert`. A `query` takes `testID`, `role`, `label` or `contains`, and reads the screen first. `x` and `y` in the phone's pixels act at once. The answer comes when the screen has come to rest, or after a few seconds if it keeps moving.

Four more actions change the phone itself instead of touching its screen. They go through the same claim and the same log:

```bash
act() { curl -fsS -H "$auth" -H 'Content-Type: application/json' -d "$1" "$base/devices/emulator-5554/actions"; }
act '{"type":"permission","app":"org.example.app","permission":"camera","allow":true}'
act '{"type":"location","lat":45.5017,"lon":-73.5673}'
act '{"type":"display","dark":true,"font_scale":1.3,"rotation":"landscape"}'
act '{"type":"erase_app","app":"org.example.app","sure":true}'
```

- `permission` allows or takes away without the pop-up. Short names are `camera`, `microphone`, `location`, `contacts`, `calendar`, `notifications`, `photos`, `bluetooth`, `phone` and `sms`; a full name such as `android.permission.CAMERA` works too. Android closes an app when a permission is taken away from it.
- `location` sets where the phone says it is. It works on an emulator only so far.
- `display` takes any of `dark`, `font_scale` (0.85 to 2, usual size 1) and `rotation` (`portrait`, `landscape` or `auto`). They stay until changed back.
- `erase_app` deletes everything the app has saved, its sign-in and its permissions too. It cannot be undone, so it does nothing without `"sure": true`.

A look lists what can be read or tapped as short numbered lines. Agents tap a line by its number, and can send several actions at once and get the next look back with the reply:

```bash
curl -fsS -H "$auth" "$base/devices/emulator-5554/look"
curl -fsS -H "$auth" -H 'Content-Type: application/json' -d '{"agent":"reply-check","actions":[{"type":"tap","n":4,"look":1}],"then":"look"}' "$base/devices/emulator-5554/actions"
```

A number from an old look is refused when the screen may have changed since. Typing takes plain English characters only, and what was typed is not logged.

## Text as an iPhone draws it

Surface draws text in its own typeface, Inter, and the same on every computer. An app whose JSON has `"font": "apple"` is drawn in an iPhone's typeface instead: each line is measured and drawn by the Mac's own text engine, three pixels to a unit as an iPhone has them, and averaged down to Surface's one. Kerning, the letter spacing Apple gives each size, all nine weights, other scripts and emoji in colour come with it.

Only a Mac can do this. Apple's typeface may not be shipped, so on Windows and Linux the same app stays in Inter. `font` in a session's `screen` says which one a screen got, and the page shows what the server drew. A React Native screen opened as `ios` asks for it by itself.

Text drawn this way was graded against iOS 26.5 in Xcode's Simulator, on a screen of 25 texts. No pixel was off, black text was identical, and the largest difference was 3 of 255, in an emoji. Emoji at other sizes can sit a phone pixel off. [The React Native notes](rn-host/README.md#grade-apples-text) say how it was measured and what is still open.

## Boxes and pictures on an iPhone's pixels

An iPhone has 3 pixels to a unit, and it puts every box, border and picture on them. An app whose JSON has `"pixels": 3` is drawn the same way: each box goes on the phone's pixels where React Native's layout puts it, a border is a whole number of those pixels thick, a picture is scaled as the phone scales it, and the result is averaged down to Surface's one pixel a unit. `pixels` is a whole number from 1 to 4. Without it Surface draws on its own pixels. This works on every computer, and a React Native screen opened as `ios` asks for 3 by itself.

Two whole screens were graded this way against iOS 26.5 in Xcode's Simulator, where React Native drew them in Expo Go. Of 329,160 pixels, 10 are off on a photo feed and 79 on a screen of boxes, borders and pictures. A pixel is off when a colour channel is more than 12 of 255 away. No real iPhone has been compared. [The React Native notes](rn-host/README.md#grade-a-whole-screen-against-ios) list the rules this found. Four later screens, one of them not seen before its grade, are in [How Surface compares with an iPhone](rn-host/IOS.md), with what is still open.

Two of those rules hold for every app, with or without `pixels`. What sticks out of a view now shows, unless the view is a scroll view or has `"overflow": "hidden"`; it still cannot be touched there. And a border takes room inside its box, as padding does.

## Connect an agent

Every `/v1` request including WebSocket upgrades needs a bearer token. Treat it as full control of this local instance. The server creates a private token file unless you set `SURFACE_TOKEN` before startup. The default directory is `var/optchat`, relative to the server working directory. Override it with `SURFACE_OPTCHAT_DIR`.

```bash
base=http://127.0.0.1:8787/v1
auth="Authorization: Bearer $(cat var/optchat/access-token)"
created=$(curl -fsS -H "$auth" -H 'Content-Type: application/json' -d '{"app":"condo"}' "$base/sessions")
sid=$(printf '%s' "$created" | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')
curl -fsS -H "$auth" "$base/sessions/$sid/observe"
curl -fsS -H "$auth" -H 'Content-Type: application/json' -d '{"type":"tap","query":{"testID":"ticket-t1"}}' "$base/sessions/$sid/actions"
curl -fsS -H "$auth" "$base/sessions/$sid/screenshot.png" -o ticket.png
curl -fsS -H "$auth" -X DELETE "$base/sessions/$sid"
```

Check the action report's `ok`, `code`, `detail` and `claims`, even for HTTP 200. Record the observed `revision` on an action to reject stale decisions. See [the API and persistence notes](ARCHITECTURE.md) for screenshot comparisons, waits, limits and recovery.

## Run checks

```bash
cargo fetch --locked
bash scripts/check.sh
```

The checks use Rust with rustfmt and Clippy, Python 3 and Node.js. Set `SURFACE_BROWSER_TEST=1` to include a Chromium smoke test with Playwright available to Node and its Chromium installed. Both server tests start separate ephemeral loopback instances. The Rust suite includes a 10,000-message view budget check.

The three Node.js programs have their own tests:

```bash
(cd rn-host && npm ci && npm test)
(cd social-vision && node --test tests/*.test.mjs)
(cd phone-agent && npm test)
```

Each pull request runs the Rust tests and the program itself on Linux, macOS and Windows. Formatting, Clippy, the WASM comparison, the browser test and the Node.js tests run on Linux only.

```bash
./target/release/surface run --script examples/condo/check-ticket.json
./target/release/surface chat
./target/release/surface bench --sessions 100
```

The benchmark reports mean open time, elapsed time through the last ticket script and total process RSS with all sessions retained. Timings depend on the app and host. It excludes HTTP, chat I/O and screenshots.

After changing the painter, rebuild with the wasm32-unknown-unknown Rust target installed.

```bash
cargo build --locked --target wasm32-unknown-unknown --release -p surface-wasm
cp target/wasm32-unknown-unknown/release/surface_wasm.wasm crates/surface-cli/paint.wasm
node scripts/wasm-parity.mjs
cargo build --locked --release -p surface-cli
```

Yes, that is a hosted model.

### What you would be offering

- Users (or their agents) supply a task and a vision model (or you provide one).
- You run the emulator or device fleet.
- Your infrastructure handles:
  - Device provisioning
  - Screen capture / video stream
  - Action execution (tap, swipe, type)
  - Proxy / IP assignment
  - Fingerprint and TLS metadata collection
  - Ban-signal scoring and recovery actions
- The user’s model only sees screenshots (or a stream) and returns actions; it never touches the device layer directly.

### Who hosts what

| Piece | Who provides it |
|-------|-----------------|
| Vision model | User or you |
| Emulator / device | You |
| Proxy / residential IP | You |
| Fingerprint + TLS consistency | You |
| Orchestrator + recovery | You |
| Scheduling and isolation | You |

### Practical implications

- You are running a device farm / cloud-emulator service with an agent control plane on top.
- Isolation matters: each customer’s accounts, proxies, and device state must stay separate.
- Cost drivers are emulator/device capacity, residential proxies, and vision-model inference.
- Compliance and platform terms of service become your problem, because the devices and network are under your control.

So yes — users bring (or select) the model; you host the emulator fleet, the network, the fingerprinting, and the recovery loop.

 “this device / these accounts should do a tick of work.”
Inside a scheduler or worker loop that walks your fleet
At the start (or end) of a session/task for a given device
In a small CLI or cron-style entry point you run per device or per batch
In whatever process currently launches or monitors a device agent
