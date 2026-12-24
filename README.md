# Surface

Run the standalone app with Python 3.10 or later and a browser. No Cargo, pip, Node, package install or JavaScript build step is required for this path.

```sh
./surface serve --local-dashboard --bind 127.0.0.1:8790
```

Open [Surface](http://127.0.0.1:8790/canvas). The local dashboard uses a temporary key. Use it on a trusted Mac. Omit `--local-dashboard` to require a bearer token. The server accepts only loopback connections. Use `--adb off` or `--no-ios` to disable individual device transports.

Open **Builds** to run [native development APKs and IPAs](STANDALONE.md#native-development-builds). Select **Native only** to require Surface’s experimental DEX or ARM64 interpreter. The [packaged web runtime](STANDALONE.md#run-a-packaged-app) uses local Chrome or Chromium for bundled Capacitor and WebView apps.

[Standalone implementation and limits](STANDALONE.md) covers the new server, dashboard, simulator, phone transports and persistence. The iPhone launcher defaults to this implementation. Existing installs and the original Rust workspace remain available for rollback.

## Original Rust workspace

Surface runs mobile UI simulations in one local Rust process. Supply a JSON element tree or a supported JSX or SwiftUI fragment, drive the session with actions, then check its accessibility tree, assertions or pixels. OptChat adds a persistent chat and a scripted ticket demo.

Three more programs are in this repository, each with its own README:

- [`rn-host`](rn-host/README.md) runs a real React Native screen, with React itself, and turns it into an app that Surface can open. It has a simulated Bluetooth radio with fake devices, and a tool that grades Surface's drawing against the same screen on a real phone. It needs Node.js 22.15 or later.
- [`social-vision`](social-vision/README.md) is a separate Mac dashboard that reads shared tabs, clips and screenshots, and drafts posts with a local model. It runs on its own port. It can post a draft from a connected Android phone. Its agent for those phones asks before a tap or Enter that sends, buys or deletes.
- [`surface agent`](crates/surface-agent/README.md) gives goals to a vision model that works on real phones through Surface. It has a saved queue of tasks, an HTTP API for customers, and asks before it sends, buys or deletes. See [the local Android test loop](STANDALONE.md#local-android-test-loop) for boot, interaction and restart checks. [`scripts/cloud-phones`](scripts/cloud-phones/README.md) has an untried plan and scripts to run its phones in containers on a rented server.

## Start a server

```bash
cargo build --locked --release -p surface-cli
./target/release/surface serve --bind 127.0.0.1:8787 --apps examples/condo
```

The same commands work on Linux, macOS and Windows. On Windows the program is `target\release\surface.exe`. Each pull request check on GitHub also keeps the built program for all three for a week.

On macOS, `bash scripts/install-macos.sh` builds the CLI, installs it in `~/.local/bin` and starts the login service. Reinstalling ends running sessions. The built-in condo app is always available. The optional `--apps` directory contributes immediate regular files by stem. It skips symlinks and subdirectories.

Open [the simulators](http://127.0.0.1:8787/canvas). Copy the token from the checkout, paste it into **Local access token** and click **Connect**. On macOS `pbcopy < var/optchat/access-token` copies it, in PowerShell `Get-Content var\optchat\access-token | Set-Clipboard`, and on Linux `cat var/optchat/access-token` shows it. The token stays in the tab's session storage. Reload old tabs after an upgrade. **New simulator** opens one or many screens of an app, and can let an agent run the app's example on each. Select a screen to see its layers, leave comments for the next agent, and read under **Activity** what was done and what the agent remembers. **Control** lets you tap, scroll and type on it. Screens that agents open through the API appear by themselves.

**New simulator** also opens an app file: an APK or IPA whose screens are web pages, as Capacitor makes them. Its web code runs offline in a private Chrome, which has to be installed (or named in `SURFACE_CHROME`), on macOS and Linux. The same works in a terminal, where `--script` and `--png` are optional:

**Install app** puts any APK on one Android phone or on all that are on, or an IPA on an iPhone VM, and says for each phone that refused it why. An app that comes in several parts (`.apks`, `.xapk`, `.aab`) has to be made into one APK first.

**Add photo** puts a picture or a video in the gallery of one phone or of all that are on, so that an app there can pick it, as for a post. It takes JPEG, PNG, GIF, WebP, HEIC, MP4, MOV and WebM files of up to 1 GB, on Android phones and in the iOS Simulator, but not on an iPhone VM. On Android they are in the album Surface. Surface keeps the file until **Forget file**, which leaves the copies on the phones. A program does the same with `POST /v1/media/NAME`, with the file as `application/octet-stream`, and then `POST /v1/media/ID/add` with `{"devices": ["emulator-5554"]}`.

```bash
surface run --spec app.ipa --script steps.json --png screen.png
```

Open only packages you trust. The app's native code does not run, so a camera, notifications and the like are missing; the session lists what the app asked for. `--spec` also takes a screen in JSON, JSX or SwiftUI.

Set `SURFACE_ASSETS` to the one folder `Image` nodes may load PNG and JPEG files from. Without it, or for a file outside it, an image paints as a labeled box.

## Local iPhone VM on Apple silicon

`surface` starts and stops an iPhone that is already installed. It names the folder and the machine from `SURFACE_IOS_HOME` and `SURFACE_IOS_MACHINE`:

```bash
surface ios status
surface ios start
surface ios check    # a true picture and the layers, without touching anything
surface ios stop
```

`surface serve --ios-on-demand` also lists it under **+ Phone**, where **Start** turns it on. It keeps running when Surface closes, and only `surface ios stop` turns it off. Surface starts it once, however often it is asked, and refuses while another program has its disk open. If its installation was interrupted after a completed restore, run `scripts/ios-vm.sh resume`. Installing one is the launcher's work:

[Surface's launcher](scripts/ios-vm.sh) uses an iPhone 16 guest from an Apple iOS 26.6.2 IPSW with guest modifications. It connects directly to the local VM socket. The dashboard and controls run in Surface. They require no vphone account, Launchpad subscription, Xcode Simulator, ADB or separate automation HTTP server.

For an already provisioned machine, run `scripts/ios-vm.sh up` from this checkout. Open [Surface on port 8788](http://127.0.0.1:8788/) and choose **Surface16**. The launcher enables `--local-dashboard` so the browser connects automatically with a temporary key. Use this mode only on a trusted Mac. Other local programs can also request dashboard access. The saved API token stays out of the page. Normal `surface serve` still asks for it. Keep the VM upright and use the full display. **1:1** maps a guest pixel to a display pixel at the current browser zoom. **Fit** shows the whole phone. **Save PNG** returns the original full-size lossless frame. Surface rejects a compressed fallback. The canvas polls for PNGs with a half-second delay between frames. Use the VM window for fluid motion.

**Control** supports taps, long presses, swipes, text entry and Home. Back looks for an explicit Back button. Other navigation controls can be tapped directly. The REST device ID is `ios-vm-Surface16`. Coordinates in actions and trees are display pixels. Only elements exposed by the guest accessibility tree appear as layers.

During setup, open `scripts/ios-vm.sh serve` in a second terminal. The dashboard samples the extracted files every 10 seconds with Python 3 and reads the uncompressed sizes from the ZIP directory of each IPSW. It uses the average write speed since extraction started on macOS. After two minutes without a write it marks the previous estimate as paused. The time excludes restore and first boot. Keep `SURFACE_IOS_IPSWS` the same for creation and the dashboard. If the archive pair cannot be identified, only the extracted byte count is available.

Stop the server with Ctrl-C. The VM runs independently until `scripts/ios-vm.sh stop`. Use `scripts/ios-vm.sh status` to list machines, `start` to boot just the VM, or `serve` to start just the dashboard. To include the VM in a normal Surface server alongside Android, set `SURFACE_IOS_VM_SOCKET` to the absolute path of its `vphone.sock` and omit `--adb off`.

### Reproduce the host and provision a new VM

Use a macOS Apple silicon host that passes the runtime preflight, Git and Python 3.10 or later. Allow space for both firmware archives, temporary restore files and a growing 32 GB virtual disk. The launcher prefers the dedicated `/Volumes/SurfaceIOS/surface-vphone` when mounted, then `/Volumes/SurfaceAndroid/surface-vphone`. To remount a dedicated workspace after reboot, run `hdiutil attach -nobrowse /Volumes/LaCie/SurfaceIOS.sparsebundle`. Set `SURFACE_IOS_HOME` to another absolute APFS directory if needed and keep it set for later commands. `SURFACE_IOS_IPSWS` can point to a separate firmware cache. Use `SURFACE_IOS_MACHINE` and `SURFACE_IOS_PORT` to override the machine name and port.

```bash
scripts/ios-vm.sh fork       # create or check the local source branch
scripts/ios-vm.sh runtime    # verify the matching release bundle and check the Mac
scripts/ios-vm.sh build      # check the standalone launcher or build the optional Rust server
scripts/ios-vm.sh create     # first time only, requires network and Apple restore signing
scripts/ios-vm.sh up
```

For an existing firmware cache, use `scripts/ios-vm.sh create-cached` in place of `create`. This checks the local IPSW manifests for the iPhone 16 and cloudOS builds, then passes both local paths explicitly. Missing or ambiguous firmware stops setup. Restore still contacts Apple for signing. The standard creation path first exercises DFU in a disposable VM. A cold launch may miss the pinned host’s 30-second ECID deadline, so the check allows a warm-up and measures a second launch when needed. Run `scripts/ios-vm.sh dfu-check` to test this independently.

On an external volume with the matching cloudOS 26.4 driver in `gpu-drivers/26.4_23E5207q/AppleParavirtGPUMetalIOGPUFamily.bundle`, `create-cached` uses a separate restore step. It uses the pinned fork’s standalone hypervisor, built locally with Make and the Apple command-line tools if needed. The two-CPU guest uses 2 GB during setup. Its disk stays on the external volume. The host keeps the small NVRAM and SEP storage files in a private directory on the startup disk during restore, then copies them back after shutdown. This keeps a slow disk from timing out the guest’s `commit_sep_os` step. Keep the driver with its matching firmware cache. A new machine without this driver uses the host’s normal cloudOS provisioning.

`scripts/ios-vm.sh restore-prepared` is for a stopped, newly prepared and patched VM with an empty disk. It refuses an allocated disk. Check `<machine>.restore.log` and `<machine>.install.log` in the VM home for the individual stages. The installer needs more than 50 GiB free on the VM volume and sufficient backing storage. If restore completed and installation stopped, run `scripts/ios-vm.sh install` to retry only installation with the saved disk and firmware. This checks the restore log, receipt and saved state first. The external path ends after installation. Use `start` followed by `check` for first boot verification. Keep VM logs private because they can contain device identifiers.

On the two default external volumes, the launcher keeps the pinned release bundle in `~/Library/Application Support/Surface/vphone-3.1.1/` and verifies its signature before launch. Loading the host from a busy external disk can exceed the temporary VM’s ECID timeout. If the installed bundle is missing, the launcher can restore it from the external `runtime/VPhone.bundle`.

The source fork lives in `source/` under the VM home. A dedicated iOS volume can reuse the original SurfaceAndroid fork and release archive when mounted. Its base is [vphone-cli 3.1.1](https://github.com/Lakr233/vphone-cli/tree/ca6644837e20ada2c931de0c5a9ed4bafee5ae6e), commit `ca6644837e20ada2c931de0c5a9ed4bafee5ae6e`. The launcher keeps local commits, checks ancestry and never pulls on startup. Preserve [the MIT notice](https://github.com/Lakr233/vphone-cli/blob/3.1.1/LICENSE) and third-party notices when redistributing. Apple firmware is separate and stays outside this checkout.

By default the launcher uses the pinned release bundle after SHA-256 and code signature checks during setup. To compile the local fork, use `scripts/ios-vm.sh build-host` with Xcode installed, then `export SURFACE_IOS_HOST=source` before creating or starting a VM. A missing source build fails explicitly. You can run the prebuilt host without compiling it. The standard creation path checks first boot and then stops the VM. A failed create leaves its files intact for diagnosis. Check [the pinned VM guide](https://github.com/Lakr233/vphone-cli/blob/3.1.1/Documents/en/machines/create-and-run.md) before retrying a stage.

With the iPhone stopped, `scripts/ios-vm.sh copy Surface16-2` makes another one that can run beside it, with an identity of its own. Choose it with `SURFACE_IOS_MACHINE=Surface16-2`, and give its dashboard another `SURFACE_IOS_PORT`. `scripts/ios-vm.sh keep clean` saves the state of the disk under a name, `back clean` returns to it and drops what was done since (it asks first, and a script needs `--sure`), and `kept` lists the names. On an APFS volume neither takes space until something on the disk changes. Each iPhone that runs needs memory of its own.

**With little room on the Mac.** An iPhone's disk takes about 20 GB, and on a spinning drive it is too slow to use. `scripts/ios-disk.py` leaves the disk image on that drive and keeps only what the iPhone changes on the Mac, in what macOS calls a shadow file. What iOS reads to start can be copied there too, once:

```bash
python3 scripts/ios-disk.py open      # attach /Volumes/LaCie/SurfaceIOS.sparsebundle
scripts/surface-local.sh start
python3 scripts/ios-disk.py learn     # for ten minutes, or until Ctrl-C: note what it reads
scripts/surface-local.sh stop
python3 scripts/ios-disk.py warm      # copy that to the Mac
```

Run `learn`, `stop` and `warm` again if it is still slow to start. Afterwards `open` and `start` are enough. On an M4 Mac with the image on a USB hard disk, this took 4.5 GB of the Mac instead of 20. `status` shows how much it is now. It grows as the iPhone is used, so keep a few GB free. The shadow file belongs to the image as it is: always attach the image with `open`, as a change made without it means the two no longer fit, and `open` then refuses. `forget --sure` drops all that changed and frees the space. `SURFACE_IOS_IMAGE` names another image.

With a running VM, run `scripts/ios-vm.sh check` for a read-only check of discovery, pixels and accessibility through the standalone device routes. It prints the version, dimensions and layer count.

Run the isolated protocol test with Node 22.15+ using `node scripts/test-ios-vm.cjs /path/to/surface`. Add `--browser` with Playwright installed to test the canvas and PNG download. This test uses a socket fixture and requires no firmware.

## iPhones on Windows or Linux

Two other projects run the same kind of virtual iPhone on a PC, in QEMU: [vphone-windows](https://github.com/atomsprout/vphone-windows) and [vphone-linux](https://github.com/YahiaAngelo/vphone-linux). Surface does not contain, install or start them. Once such an iPhone runs, tell Surface its name and where it answers, and it is listed and driven like any other phone:

```bash
SURFACE_IPHONES="Shop=127.0.0.1:4456" surface serve                  # Windows
SURFACE_IPHONES="Shop=/tmp/vphone-vsock/3.sock" surface serve        # Linux, started with VSOCK=uds
```

Name several with commas between them. A number alone is a port of this computer. Surface accepts no other computer's address, because whoever reaches that port controls the phone without a password. Its ID is `ios-vm-` and the name. Tested with a stand-in that speaks the protocol of vphone 3.1.1, the version both projects use, and not yet with a real one.

## Saved Samsung on Apple silicon

For a configured SM-S916B, run `surface samsung --install` once with the `surface` you
keep, and log in again. This registers the local `com.surface.samsung` launch agent, in
place of an older one that needs `scripts/samsung-phone.py`. `surface samsung` turns the
phone on without one, and stays until it is off. The Mac login service installed by
`bash scripts/install-macos.sh` and ordinary `surface serve` launches request the same
phone. Servers started with `--adb off` skip it.

Surface uses `~/Samsung-Phone-Emulator/tools/macos/run-stock.sh` with 4 GiB RAM,
`DM2Q_SLOW_DISK=1`, and `boot-inputs/S23`. It waits for LaCie and mounts
`/Volumes/LaCie/surface-android.sparseimage` at `/Volumes/SurfaceAndroid` if needed.
Keep `run-macos/S23-disk.img` and its adjacent EFS and hardware vault files
together. If any are missing the launcher stops before first-run setup.
The firmware inputs stay separate from the writable disk.

To reopen a closed phone, choose **+ Phone → SM-S916B** or use
`surface phone start SM-S916B`. The guest registers its own ADB serial.
Use `adb devices -l` to find it. A second `adb connect` to the same port
can interrupt the connection. On a new Mac, approve its key on the phone.
The saved authorization belongs to the same Mac user and ADB key.

The phone can take several minutes to appear on slow storage.
Check `~/Library/Logs/surface-samsung.log` for boot progress and
`~/Library/Logs/surface.log` for discovery errors.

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
surface phone copy Pixel_A Pixel_B Pixel_C
surface phone start Pixel_A Pixel_B Pixel_C --small
surface phone stop --all
```

Surface puts a small helper in `/data/local/tmp` on the phone, which reads the screen in about 30 ms. Android's own `uiautomator dump` takes two seconds, and is used when the helper cannot run. Android lets one program at a time read the screen, so other test tools can do it a minute after Surface last did. The helper's source is in `crates/surface-android/helper`, and `build.sh` there builds it again after a change.

A phone needs about 3 GB of free memory, and a new one about 4 GB the first time. Surface holds the start of one that does not fit, and starts it by itself when enough memory is free, first come first served. The page shows it as waiting, with **Cancel** beside it, and `surface phone start` stays until its turn. `--force` starts it at once. A phone that is still starting has its memory kept apart for it, so two started together do not both count the same free memory. Phones that wait are forgotten when Surface stops.

`--small`, or **Small phone** on the page, gives the phone 1.5 GB of memory instead of 2.5 GB, which takes about 0.9 GB less of the computer's. It suits one or two apps at a time, best with slim mode. A small phone keeps no saved state, which frees about 2.5 GB of disk, so every start takes about 20 seconds instead of a few. It keeps its apps and data whichever way it starts. Android 14 gets slow and ends apps with less memory than that, so Surface offers nothing smaller on that Android.

`--lite`, or **Lite phone** on the page, makes a new phone from the Android that Google builds for automated tests, and gives it 1 GB of memory. With an app open it takes about 1.6 GB of the computer's memory and 0.6 GB of disk. That Android is bare: it has no Google apps or services, no launcher, no settings app and no on-screen keyboard, so it suits an app that needs none of them. It is also built not to draw its screen, which Surface switches back on when the phone starts. A phone stays what it was made as, and a lite one starts in about 15 seconds every time. Get the image once with `sdkmanager "system-images;android-34;aosp_atd;x86_64"`, which takes 8 GB of disk shared by all lite phones.

**Copy**, or `surface phone copy`, makes more phones from one that you prepared: install the apps, sign in, turn it off, and copy it as often as you need. A copy has the same apps, data, accounts and Android identity as the first, and is on its own from then on. An app may sign one of them out, or not allow the same account on several phones. Without a new name it is called `Pixel_A_2` and so on. On a disk that clones files, as a Mac's does, a copy takes little room until the two differ; on others it is a full copy.

`start` and `stop` take several names, and `stop --all` or **Stop all** turns off every phone on this computer. Phones that do not fit in memory wait for their turn, as below.

**All phones**, beside **Control**, repeats what you do on the chosen phone on every other phone that is on. A tap on something with a name is made on what has that name there, wherever it is. A phone that does not show it is left alone, and the page says which. A tap on something without a name, a swipe and a scroll go to the same place in proportion to the screen. Agents do the same with `POST /v1/devices/actions`, giving `phones` as a list of ids or `"all"`, and `actions`. To give every phone a goal instead of steps, use an order to [`surface agent`](crates/surface-agent/README.md).

**Procedures** are steps kept under a name, up to 200, to run on many phones now or later. `POST /v1/procedures` keeps one, as `{"name": "morning", "actions": [...]}`, and `POST /v1/procedures/morning/run` with `{"agent": "me", "phones": "all"}` runs it. Surface writes down after each step how far each phone came, so a phone that stopped goes on from there, also after a restart, and one that is through does nothing. If Surface ended in the middle of a step, it does not guess whether that step happened: it asks you to look and to run it with `from`, the number of the step to begin at. `"from": 1` does it all again. Over MCP the tools are `keep_procedure` and `run_procedure`. Surface does not solve robot checks, and signing in stays with you.

At most a quarter of the computer's cores, and at least two, start a phone at the same moment. The others wait and follow by themselves. `adb` looks for up to 64 emulators instead of its usual 16; an `adb` server that already ran before Surface keeps its own limit until `adb kill-server`, and `ADB_LOCAL_TRANSPORT_MAX_PORT` sets another.

**LDPlayer** on Windows: Surface finds `ldconsole.exe` in `C:\LDPlayer`, or where `SURFACE_LDPLAYER` says (`off` leaves it out). Its instances are then in the same list under their own titles, and start, stop and copy like the others. Turn on ADB debugging in the instance's settings if it stays on **Starting**. This was tested with a stand-in for `ldconsole.exe` only, not yet with LDPlayer itself.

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

Actions are `tap`, `long_press`, `type`, `swipe`, `scroll`, `back`, `home`, `key`, `open`, `wait` and `assert`. A `query` takes `testID`, `role`, `label` or `contains`, and reads the screen first. A `swipe` goes from `from` to `to`, and with `"hold": true` it picks up what is there first, as to move an item of a list (Android only). `x` and `y` in the phone's pixels act at once. The answer comes when the screen has come to rest, or after a few seconds if it keeps moving. A slow phone can still show the old screen then, so the next `look` waits up to 2 seconds after the action for another one.

While an agent has claimed an Android phone, Android's animations are off, so the next screen is there at once. They come back as they were when the claim is released or runs out. What the phone had is kept on the phone itself, in the setting `surface_still`, so if Surface is stopped in between, it puts them back the next time it starts.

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

A number from an old look is refused when the screen may have changed since. What was typed is not logged. On Android, accents, emoji and other scripts are put into the text field directly, as the keyboard command knows only plain English characters. A field that an app drew by itself can refuse that, and the action then fails and says so.

## Cloud phones

Surface can also run Android phones on [E2B](https://e2b.dev), so that they take no memory here. They are off until you set these for `surface serve`:

| Setting | What it is |
| --- | --- |
| `E2B_API_KEY` | Your E2B key. It stays on this computer. |
| `SURFACE_CLOUD_IMAGE` | The E2B template or snapshot that each new phone is a copy of. |
| `SURFACE_CLOUD_PHONES` | How many may run at once. 3 when not set. |
| `SURFACE_CLOUD_IDLE_MINUTES` | How long one runs after its last use, up to 60. 30 when not set. |

Then use **+ Phone → Add cloud phone** on the page, or:

```bash
surface cloud start Shop_1
surface cloud list
surface cloud stop Shop_1
surface cloud remove Shop_1
```

A cloud phone is listed with the others and does what they do. It keeps the same address, such as `127.0.0.1:5701`, so `surface agent phone give` lasts through a stop. **Stop** pauses it with its apps and sign-ins. **Remove** deletes them for good. A phone that no agent claims and nobody acts on is paused by E2B when its time is over, also when Surface has crashed. Surface takes up the running ones when it starts again. It touches only machines that carry its own label, so others on the same E2B account are safe.

E2B bills a phone while it runs. The machine is closed to everybody without its own token, which only the holder of the key can get.

To make an image, prepare an E2B machine and take a snapshot of it while it runs:

1. Android runs in an emulator, with `adb` listening on port 5555 of the machine itself. E2B has no `/dev/kvm`, so the emulator needs `-accel off`.
2. `scripts/cloud-phones/e2b-relay.js` runs beside it under Node, with the `ws` package installed.

The Android image comes under Google's licence, which you accept when you install it. Every phone starts as a copy of the snapshot, so sign in to nothing before you take it. These are emulators without a graphics card: slower than a real phone, and some apps do not run on them. `scripts/cloud-phones` also has an untried plan for phones on a server that you rent yourself.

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

### As MCP tools

`surface mcp` gives an agent program such as Claude Code the phones of a running `surface serve` as tools: `phones`, `claim`, `release`, `look`, `act`, `screenshot`, `apps`, `install`, `media`, `add_media`, `crashes` and `system_log`. Most programs take it in this form:

```json
{"mcpServers": {"surface": {
  "command": "/path/to/surface",
  "args": ["mcp", "--agent", "reply-check"],
  "env": {"SURFACE_OPTCHAT_DIR": "/path/to/surface-public/var/optchat"}
}}}
```

`SURFACE_OPTCHAT_DIR` is the folder that the server keeps its files in, with its key. `--url` names another port. The tools act as one agent, with the name after `--agent`, and what it claimed is released when the program closes. They reach only a Surface on the same computer. They cannot start or stop a phone, or erase an app, and `add_media` puts only files on a phone that were sent to Surface before. The program sees all that is on a phone's screen, and the model behind it does too.

## Run checks

```bash
cargo fetch --locked
bash scripts/check.sh
```

The checks use Rust with rustfmt and Clippy, Python 3 and Node.js. Set `SURFACE_BROWSER_TEST=1` to include a Chromium smoke test with Playwright available to Node and its Chromium installed. Both server tests start separate ephemeral loopback instances. The Rust suite includes a 10,000-message view budget check.

The two Node.js programs have their own tests:

```bash
(cd rn-host && npm ci && npm test)
(cd social-vision && node --test tests/*.test.mjs)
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
