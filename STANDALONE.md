# Standalone Surface

The executable [surface](surface) loads [surface_app](surface_app/) directly. It runs with the Python standard library and uses native browser APIs for the dashboard. The examples in `examples/` are data. Imported screen specs are data. The optional packaged-app runtime runs bundled web code in a separate browser process.

## Start locally

```sh
./surface serve --local-dashboard --bind 127.0.0.1:8790
./surface run --script examples/condo/check-ticket.json
./surface run --spec examples/condo/Row.jsx
./surface run --spec examples/condo/Form.swift
./surface bench --sessions 100
```

The [workspace](http://127.0.0.1:8790/canvas) opens on Home. Choose **Builds → Run on 3 displays** for three independent CondoDesk sessions. Each runs the 17-step ticket flow. The sidebar lists connected phones, sessions, supplied agent names and any sessions you feature. Search or filter the workspace, drag the canvas, use the zoom controls or press 0 to fit all. Select a frame to inspect layers and session comments. Open its live screen to send input. The sidebar opens live screens directly. Fit and 1:1 adjust the display scale. Save PNG keeps a device's original image.

Recordings shows previous simulator layouts captured after visible changes, including changes within an action batch. Each active session retains up to 32 layouts or 4,096 nodes total in memory. Closing, expiration or restart clears this history. Restoring a saved chat starts a new frame history from its checkpoint. Device previews show live screenshots only. Settings controls phone refresh and frame labels. Comments belong to the session.

## Extract web records

Magic Scraper is optional and is not required to start Surface. Install the pinned commit once:

```sh
python3 scripts/install-magic-scraper.py
./surface scrape status
./surface scrape https://example.com --render auto --field title=h1
./surface scrape read RUN_ID --section records --limit 5
./surface scrape prepare shop https://example.com/login --ready-selector '#account' --headed
./surface scrape https://example.com/orders --profile shop --render always
```

The same work is `GET /v1/scrape`, `POST /v1/scrape`, `GET /v1/scrape/RUN_ID`, `POST /v1/scrape/session` and `GET /v1/scrape/session/NAME`. Saved runs and login profiles stay in the Surface data folder under `magic-scraper/`. Surface refuses private and local addresses unless `SURFACE_SCRAPE_ALLOW_PRIVATE=1`. Use sources you have permission to read. The installer includes the original browser and CAPTCHA extras alongside PDF and Parquet support. For rendering, install [Blood Browser](third_party/MAGIC_SCRAPER.md#use-blood-browser) in `var/bin` or on PATH. Use `--headed` for an interactive sign-in with an installed Chrome or Chromium browser. Blood can then reuse the saved profile.

## Run a packaged app

In **Builds**, choose an APK or IPA from a trusted source. An Android package needs an Android manifest and classes.dex, and an iOS package needs an app bundle with Info.plist and its executable. Surface looks for index.html under assets/public or assets/www on Android and public or www in the iOS app bundle. It serves those files from the archive in memory. No app is installed. Each session runs the bundled application JavaScript in its own headless Chrome or Chromium profile on macOS or Linux. Set `SURFACE_CHROME` to select an executable. This is an optional requirement for packaged apps.

Use the screen to tap, swipe, type or paste text. Select **Reload** to restart the page with its local data. **Close session** discards the temporary profile and its files. The workspace retains up to 32 recorded PNG frames with a 16 MiB history budget per app. The loader accepts up to 128 MiB per package and 32 MiB per asset. Four packaged apps can be open at once.

Surface owns package detection, resource loading, the Capacitor bridge, session lifecycle, gestures, element inspection and recording. The browser renders the app's web code. Surface does not invoke the native entry point, load native plugins, decrypt apps or emulate the full operating system. The app runs offline. The renderer intercepts asset requests, blocks external destinations and uses a fresh profile. Use trusted packages only. This is not a security boundary for hostile code.

The bridge implements app metadata, listener registration, preferences, session-local string files, language, basic device details, offline status and screen orientation. Other APIs can fall back to the app's own web plugins or fail. The inspector lists reported missing plugins. Camera, notifications, native audio playback, streaming, platform authentication and native-only Android or iOS apps are outside this runtime.

### Script and inspect

```sh
./surface run --spec /path/to/musike.ipa --script scripts/musike-search.json --png /tmp/search.png
```

POST the package as `application/octet-stream` to `/v1/builds` with the usual bearer token. The returned session has a `package` object with platform, engine and app metadata. Use the session endpoints for actions, tree, notes, log, screenshots and deletion. A historical frame has a layout at `/v1/sessions/ID/frames/N` and an image at `/v1/sessions/ID/frames/N.png`. Actions support tap, long_press, swipe, scroll, type, backspace, enter, back, wait, assert and reload. Scripts can match visible layers by label, role and testID. A screenshot can differ from the last recorded action when the app animates.

### Verification

- `python3 -B scripts/test-webview.py -v` checks package errors, network restrictions, reload and profile isolation.
- `python3 -B scripts/test-packaged-apps.py /path/to/releases -v` runs offline flows against [Mori v4.9.0](https://github.com/coflyn/Mori/releases/tag/v4.9.0), [Musike v1.6.0](https://github.com/Ernani1234/musike/releases/tag/v1.6.0) and [Shazarr v0.3.10](https://github.com/cstaelen/shazarr/releases/tag/v0.3.10). Use the names Mori, musike and shazarr, each with .apk and .ipa extensions. These packages are not redistributed.
- `PACKAGE_INPUTS=/path/to/releases node scripts/test-workspace.cjs` adds browser interaction tests for Mori.apk and musike.ipa with Playwright.

## Local Android test loop

Use the Mac launcher with a locally installed Android SDK containing the emulator, adb and the Android 34 default arm64-v8a system image. Set ANDROID_HOME and put adb on PATH. This creates a new persistent test AVD, separate from personal phones and existing AVDs. The managed dashboard sees the configured Surface AVDs and the selected iPhone. Launching the generic server directly retains its standard ADB discovery policy.

```sh
scripts/surface-local.sh serve
# From another shell with the same environment
scripts/surface-local.sh android start --locale en-CA --zone America/Toronto
scripts/surface-local.sh android check
scripts/surface-local.sh android stop
scripts/surface-local.sh android start
scripts/surface-local.sh android check
```

The check claims that exact test device, opens Settings through Surface, verifies a changed PNG and UI tree, returns Home and releases the claim. The first boot may take several minutes. The launcher waits up to 15 minutes and preserves the disk on timeout. Use `android status` to inspect boot state and guest network, locale and timezone readbacks. Use `--slot 1` through `--slot 5` after each Android subcommand. A slot has a persistent UUID, its own disk, ADB port and a private Wi-Fi address assigned by Android Emulator 36.5 or later. Readiness requires a real address, no collision with another connected local slot, and matching language and time zone. See [Android Emulator networking](https://developer.android.com/studio/run/emulator-networking-interconnect). The shared emulator LAN allows communication between participating test guests. It does not provide separate public IPs, geographic egress, or tenant network isolation. No hardware fingerprints are modified.

The default profile root is `var/android-local`, or the existing `/Volumes/SurfaceAndroid/surface-local` if that volume holds the first profile. Set SURFACE_ANDROID_HOME to choose another directory. SURFACE_OPTCHAT_DIR holds the dashboard state, SURFACE_IOS_PORT sets its loopback port (default 8795). Use identical environment settings in both shells. Configure [account aliases](crates/surface-agent/README.md) in `surface agent` for customer-scoped task routing. Aliases do not manage credentials or logins inside apps.

## Native development builds

In **Builds**, check **Native only** and choose a trusted APK, IPA, DEX, or thin ARM64 Mach-O. The inspector shows the engine and entry class. Click a field and type, then press a button. Live sessions retain app state, actions and up to 32 distinct frames in memory. Reopening a package starts fresh. The existing session idle timeout is 30 minutes.

The Python runtime reads the executable and interprets a subset of its instructions. Surface draws the supported controls and dispatches taps to compiled callbacks. No browser engine, VM, SDK, device or external executable is needed to run these builds from the CLI. The dashboard itself is a browser client.

- Android links up to 32 contiguous DEX files within the shared size limit and can resolve the launcher Activity from the manifest and switch between supported activities. Supported features include a subset of Java collections, string and numeric operations, default AAPT2 resources, editor actions, tap and fling listeners. Selected AndroidX activities, widgets and Kotlin helpers work. Initial text-only Compose callbacks have been tested against Java declarations matching the Compose ABI. Recomposition, general Compose layouts and Android exception unwinding are unsupported. APK-local arm64-v8a ELF libraries can run small JNI exports with integer and string operations through the ARM64 interpreter. Dynamic registration and native dependencies remain unsupported.
- iOS runs a named Objective-C controller or an app delegate launch method from an unencrypted ARM64 executable with symbols. The interpreter supports selected scalar and floating-point instructions, dyld bindings, UIKit, Core Animation layers and synthetic Core Motion readings. Selected single-view SwiftUI builds can update state and invoke button closures. A compiled NIBArchive v1 storyboard can load one entry controller with outlets and actions. UIKit also supports selected primary UIAction handlers. Auto Layout, general navigation and full iOS startup are unsupported.
- Surface uses its own renderer and fonts. Layout, timing, graphics and framework behavior are approximations. Unsupported apps may fail to open or produce different results. Use only trusted packages up to 8 MiB.

### Live Metal frames and app approval

With Metal enabled, select **Builds → Live Metal frames** before opening GPU Check. For a reviewed IPA outside the catalog, create a local allowlist containing one lowercase SHA-256 digest per line and point the server at it. Keep this file separate from uploaded packages.

```sh
shasum -a 256 /path/to/reviewed.ipa | awk '{print $1}' >> var/metal-allowed
SURFACE_METAL_ALLOWLIST="$PWD/var/metal-allowed" scripts/surface-local.sh serve
```

Use **App package** to open that exact file. Hardware access loads native graphics libraries in the server process. Review the app and its shaders before adding its digest. The compatibility lab and scenario workers run without GPU access.

For API clients, POST the IPA bytes as application/octet-stream to `/v1/builds/native-live` or POST JSON `{}` to `/v1/releases/gpu/live`. While the session is active, POST `{}` to `/v1/sessions/<id>/gpu-frame`. Each request steps guest callbacks and returns the latest PNG or JSON with an active flag. A hidden viewer stops requesting frames. The live screenshot endpoint shares that framebuffer. Frame history retains the final control layout, not a video. Timing is virtual. Intermediate presentations can be coalesced. GPU Check returns to its report on completion.

### Android document folders

Surface can return a session-only folder for Android’s `OPEN_DOCUMENT_TREE` request. The app receives the result of choosing or cancelling, and can query the folder name. The folder has no connection to the Mac’s files. File writes, actual backups, alarm delivery and grants across sessions are unsupported. Default plural resources use English singular and plural rules.

Run `python3 -B scripts/test-android-documents.py` with the cached Libre Contacts Backup and Libre SMS Backup releases to check cancellation, selection and a fresh session.

### Compatibility lab

Use a trusted F-Droid index-v2.json to sample the smallest latest APKs with license and source metadata. The optional fetch checks the file hashes against that index. Reuse the local corpus to run offline.

```sh
python3 -B scripts/lab-fetch.py /path/to/index-v2.json var/compat-lab/apks --count 240
python3 -B scripts/compat-lab.py var/compat-lab/apks var/native-releases --jobs 2
```

**Builds → Compatibility lab** shows results from `var/compat-lab/report.json`. Each unique SHA-256 gets an interpreter process, CPU and wall limits, and on macOS a sandbox denying network access and writes. Other platforms lack this sandbox. Use trusted packages only. The launcher looks for visible control labels and tries the first labeled button. A changed tree indicates a change in the node description. The lab also checks a guest-specified full-screen solid color against every rendered pixel. Use `--baseline old-report.json` to require identical package hashes and report new or lost screens separately from changes to the first blocking error. All launches in this report go through the interpreter. The emulator is checked separately. A tap error means a control rendered but invocation failed. All statuses are smoke checks. The corpus favors small apps, excludes builds over 8 MiB at fetch time and is not a market sample. Failure categories are heuristics. The JSON includes exact first errors, along with hashes, DEX and native library counts.

See [local fleet scenarios](FLEET.md) for isolated APK and IPA checks. To show aggregate health from the existing monitor in Builds, set `SURFACE_HEALTH_DB` to its SQLite database at startup. The server reads it on opening Builds. Only scores from the past day enter the mean. No account IDs are sent. In Social Vision, enter observed views and average retention under **Draft performance**. Two measured drafts for one agent and task enable reusing the leader in the next brief. Higher retention wins with views as the tiebreaker. Export to retain results. Editing a draft clears its metrics. No platform access or posting is involved.

### Published native releases

Open **Builds → Local native releases** to launch a fresh session. These buttons always use Surface’s interpreters. The 14 publisher binaries stay in the ignored directory `var/native-releases/`. The [catalog](surface_app/releases.json) pins source projects, licenses, download URLs and SHA-256 hashes. The downloader verifies F-Droid artifacts against the hashes taken from the repository index and iOS artifacts against GitHub release digests. It reuses verified local files. No app is installed on the host or on a device.

| Release | Verified path | Limit |
| --- | --- | --- |
| [Expression Evaluator](https://f-droid.org/packages/dudeofx.eval/) build 102 | Click the field, type `x=12` and press Enter, then enter `x+8`. The APK parses the expressions and stores variables in the session. Try `help` for its command list. | The interpreter supports a subset of Java methods and numeric behavior. |
| [Bad Pixel Detector](https://github.com/SibDev/BadPixels) build 4 | Swipe horizontally in either direction to cycle the eight solid colors. The runtime also dispatches clicks to the APK’s listener. | The test covers Surface’s virtual display. |
| [Red Screen](https://github.com/vi/redscreen.apk) build 3 | Enter an Android intent extra named `color` or `colour`, set its value to `blue` or `#123456`, and press Relaunch. | Wake locks, window flags and display brightness have no effect on the host. |
| [Motion Test v1.2](https://github.com/xiongnemo/ios-motion-test/releases/tag/v1.2) | Change **Simulated roll**, then tap the 3D view to recenter. The guest app delegate creates the view and runs the timer callback and matrix calculations. | Surface supplies synthetic motion data. Roll changes on input. Pitch, yaw, rotation rates and user acceleration stay zero. |
| [System Check v1.5](https://github.com/xiongnemo/ios-system-check/releases/tag/v1.5) | Launch without a controller. The guest delegate creates eight tabs. Use the tab strip, Run buttons, pagination, position visibility control and simulated roll. | See the diagnostic limits below. |
| [Click Counter](https://github.com/Renamekk/Click-Counter) | Increase, decrease and reset the counter. | Surface draws accessible controls in place of custom artwork. |
| [DadosD](https://gitlab.com/tmendes/DadosD) | Try Gerar Dados, Sobre and Back. | The clipboard is local to the session. |
| [Signboard](https://github.com/vdavid/signboard) | Hold the sign for over 600 ms to edit the text and history. | Fonts and sizing are approximations. |
| [Box Breathing](https://github.com/cosmoslab58/box-breathing) | Start, advance the timer, pause, resume and open Settings. | Time advances manually. Audio and vibration are off. |
| [Heading Calculator](https://github.com/eugmes/headingcalculator) | Set course, airspeed, wind direction and speed on the keypad. | This is a virtual test environment. |
| [GPU Check](https://github.com/xiongnemo/ios-gpu-check) | Inspect results or rerun the 83 guest cases. | Enable Metal below for OpenGL ES. |
| [Sensor Check](https://github.com/xiongnemo/ios-sensor-check) | Page through reports and change simulated roll. | No physical sensors, location, microphone or camera. |
| [Term](https://github.com/xiongnemo/ios-terminal) | Click the screen, type `help` and press Enter. Try `echo hello`, `pwd`, `cd /`, `ls`, `whoami`, `clear` or New session. | The guest handles input and sessions. Surface provides a small in-memory command interpreter. No host process, real filesystem, pipes or external programs. |
| [CPU Cores 0.3](https://github.com/Lampadina17/CpuCores/releases/tag/0.3) | Open the five SwiftUI previews from the Surface strip. | Uses the ordinary 0.3 IPA. The earlier pal-0.3 artifact was unreadable. Surface executes compiled SwiftUI bodies with default state and supplies preview navigation. Live monitoring and full SwiftUI interaction are unavailable. |

#### GPU acceleration on Apple silicon

To run the GPU tab of System Check or the standalone GPU Check on Metal, start a separate local dashboard with the hardware bridge enabled.

```sh
SURFACE_METAL=1 SURFACE_OPTCHAT_DIR=var/surface-metal ./surface serve --local-dashboard --bind 127.0.0.1:8794 --adb off --no-ios
```

Open [Surface](http://127.0.0.1:8794/canvas) and choose **Builds → Local native releases → System Check → GPU → Run**. GPU Check starts automatically. The inspector shows the actual renderer and cumulative draw, readback and compute counts from the session. The guest binaries evaluate their own test results. Display callbacks use a virtual clock, so FPS and timing results are unsuitable as benchmarks.

Surface interprets the original ARM64 instructions. It loads [ANGLE](https://github.com/google/angle) with its Metal backend for offscreen OpenGL ES and calls Metal directly for the reviewed compute kernel. Set `SURFACE_ANGLE_DIR` to a trusted matching pair of arm64 `libEGL.dylib` and `libGLESv2.dylib`. By default Surface looks in `/Applications/Cursor.app/Contents/Frameworks/Electron Framework.framework/Libraries`. Cursor does not need to be running. No libraries are bundled. An absent or unusable Metal device fails initialization.

Hardware access requires opt-in plus either a pinned catalog digest or an explicit local digest. The implemented iOS extension subset maps APPLE fence and multisample calls to GLES 3. Framebuffer fetch uses a GPU copy of color attachment zero before drawing, for a full viewport with non-overlapping primitives. The bridge supports the apps’ offscreen GLKit views, solid-color filters, basic box and sprite rendering, and the single `add_one` Metal kernel. Explicit software Core Image requests use the CPU. The separate Metal tab’s full renderer, general Metal apps, arbitrary uploaded shaders and physical presentation timing remain outside this bridge.

```sh
SURFACE_METAL=1 python3 -B -S scripts/test-metal-compute.py -v
SURFACE_METAL=1 python3 -B -S scripts/test-metal-gpu.py -v
```

#### System Check

Surface executes the IPA's launch callback, controller factories, selected lifecycle methods and table data sources. The GPU, Metal, Effects and Pixels buttons execute guest code. Surface supplies partial software implementations of the frameworks and delivers queued callbacks using virtual time. GPU acceleration is optional as described above. The physical camera, location, photo library and display timing are unavailable. Treat all results as virtual device output. In particular, Effects does not measure actual frame rates. Some graphics calls retain properties without rendering effects. A failed or skipped diagnostic is a possible guest result even when the session is working.

In Video, the dashboard decodes the MP4 from the IPA and feeds playback samples to the guest timer. Browser playback is muted initially. Recorded frames and CLI screenshots contain the guest status and video placeholder only. Motion uses the same roll control as Motion Test.

For the session actions API, pass `{"type":"tab","index":4}` to open Motion from System Check. The live session summary includes `native.tabs`, `native.selected` and `native.active`. Use `{"type":"back"}` or `{"type":"advance","ms":5000}` when the session advertises those Android controls.

For a fresh checkout use the following commands. The first line contacts publishers only for missing packages. Running the tests after that works offline.

```sh
python3 -B scripts/fetch-native-releases.py
python3 -B -S scripts/test-native-releases.py -v
python3 -B -S scripts/test-android-expanded.py -v
python3 -B -S scripts/test-ios-tools.py -v
TEST_RELEASES=1 node scripts/test-workspace.cjs
./surface run --native --spec var/native-releases/MotionTest-1.2.ipa
./surface run --native --spec var/native-releases/SystemCheck-1.5.ipa
```

The browser test uses Playwright to interact with the dashboard. To launch a cached release via the local API, get the release IDs from `GET /v1/apps`, then send an empty JSON object to `POST /v1/releases/ID`. For direct uploads to a named iOS controller use `POST /v1/builds/native/ControllerName`. Session actions include `{"type":"enter"}`, `{"type":"swipe","from":[350,400],"to":[20,400],"ms":250}`, `{"type":"intent","extras":{"color":"blue"}}`, and `{"type":"tilt","roll":45}` where supported.

With the locally built packages in the repository, try the following commands.

```sh
./surface run --native --spec var/native-apps/Split.apk --script scripts/native-apps/split.json
./surface run --native --spec var/native-apps/Split.ipa --script scripts/native-apps/split.json
./surface run --native --spec var/native-apps/Tally.apk --script scripts/native-apps/tally.json
python3 -B scripts/test-native-apps.py var/native-apps -v
```

POST binary data to `/v1/builds/native` as `application/octet-stream` to require native interpretation. The default `/v1/builds` still prefers a bundled web app when present. A native session returns `native.platform`, `native.engine` and `native.entry`. Use the normal session endpoints for actions, tree, notes, frames, screenshots and deletion. The CLI accepts `--png path.png` for a bitmap of the final state.

### Rebuild the local apps

The packages in `var/native-apps` are local artifacts. Source and scripts are in [scripts/native-apps](scripts/native-apps). Split calculates a tip and splits a bill in whole dollars. Tally uses compiled XML, resource IDs and click listeners to count guests. Build on macOS with the iPhoneOS SDK, a JDK with javac and keytool, Android SDK platform 34 and build-tools 34.0.0. Set ANDROID_HOME or supply absolute ANDROID_JAR and BUILD_TOOLS paths. The script uses d8 from the build tools or PATH. It creates temporary development keys for both APKs. The IPA has no provisioning profile.

```sh
sh scripts/native-apps/build.sh var/native-apps
NATIVE_INPUTS=var/native-apps node scripts/test-workspace.cjs
```

The optional browser test needs Playwright. It imports both Split packages and interacts with their live canvases. The Python tests need no browser. For the earlier straight-line fixtures run `sh scripts/test-builds.sh`.

The runtime lives in [builds.py](surface_app/builds.py), [native.py](surface_app/native.py), [dalvik.py](surface_app/dalvik.py), [resources.py](surface_app/resources.py), [uikit.py](surface_app/uikit.py) and [arm64.py](surface_app/arm64.py). [Zword](https://github.com/sai2fast/zword) was used offline to inspect DEX methods and Objective-C callbacks. The design references were [APKSim's class loading](https://github.com/aglose/apksim/blob/2586c1c6cee410515c85ae74d7c5ff5e6842860e/runtime/src/main/java/dev/apksim/AppClasses.java), [PlayCover's launch path](https://github.com/PlayCover/PlayCover/blob/24bbed786fe1d5acfb0ffc2e619e126bdc09f22b/PlayCover/Model/PlayApp.swift) and [Android resource structures](https://android.googlesource.com/platform/frameworks/base/+/master/libs/androidfw/include/androidfw/ResourceTypes.h). None is a runtime dependency.

By default, the app stores its token, notes and JSON checkpoints in `var/surface-stdlib/`. The existing Rust chat logs are separate and remain unchanged. `SURFACE_OPTCHAT_DIR` overrides the storage directory. A supplied `SURFACE_TOKEN` is used for API calls. The optional local dashboard embeds a separate temporary capability in the page, so other processes on the same computer can access it. For token-only operation omit that flag.

## Phones

### On-demand iOS alongside native sessions

```sh
scripts/surface-local.sh serve
scripts/surface-local.sh status
scripts/surface-local.sh start
scripts/surface-local.sh check
scripts/surface-local.sh stop
```

The [local dashboard](http://127.0.0.1:8795/canvas) uses the saved `SurfaceLocal16` machine, Metal for supported native releases, and its own session folder. Override the machine with `SURFACE_IOS_MACHINE`. The regular `./surface` commands still default to `Surface16`. `start`, `status`, `check` and `stop` use the compiled Rust program, and `serve` this one. Only `serve --ios-on-demand` enables the **Builds → iPhone VM** start control and authenticated `POST /v1/ios/start`. The server selects the machine and executable. The request takes no paths or launch arguments.

Opening a native release or uploading a build never starts the guest or copies an app to it. Start the full iPhone explicitly for work that needs an OS. Repeated starts use the same machine. All clients of that phone share its screen, state and RAM. Use separate interpreted sessions for independent app state. The phone remains running when the dashboard closes. Stop it from the terminal when finished.

Surface launches the local `vphone-hv` executable directly in headless mode, with the saved config, firmware staged during installation, and guest daemon. Its host interface follows the [MIT vphone source](https://github.com/Lakr233/vphone-cli/tree/ca6644837e20ada2c931de0c5a9ed4bafee5ae6e). For a local build, run `scripts/ios-vm.sh build-host` on the pinned fork and set `SURFACE_IOS_HOST=source`. Source mode never falls back to a release. Alternatively point `SURFACE_IOS_BUNDLE` to a trusted built VPhone.bundle. The default uses the locally installed 3.1.1 bundle. Surface owns lifecycle and control. Hypervisor and guest services still come from vphone. No subscriptions, network updates, firmware downloads or restores take place in this launch path.

A saved disk, process or socket alone cannot establish a successful boot. Status reports preparation or host state. The dashboard opens the live phone after guest discovery. Use `check` for a lossless PNG and visible guest accessibility elements. On failure inspect `<machine>.boot.log` or `<machine>.install.log` under the selected iOS home. The stop command only requests graceful shutdown of a Surface-launched host confirmed to hold the guest disk. For older externally managed guests, set `SURFACE_IOS_LEGACY=1` when using the regular CLI to select the previous vphone-cli lifecycle.

Run `python3 -B scripts/test-ios-host.py` with the cached native releases for lifecycle and session-isolation checks. These tests use a temporary mock host and real native app files.

### Other launchers

```sh
./surface ios status
./surface ios start
./surface ios check
./surface android
./surface android NAME_OF_EXISTING_AVD
./surface samsung
```

If installation stopped after a successful restore, run `./surface ios resume` from this checkout. Stay at the Mac and approve the guest disk mounts while the prompts are open. This retries installation on the saved guest, starts it and checks the display. It does not download, extract or restore firmware. For ordinary starts use an already installed guest. The iPhone control path uses the guest's existing local VM socket. Set `SURFACE_IOS_VM_SOCKET` to override discovery. `SURFACE_IOS_HOME`, `SURFACE_IOS_MACHINE` and `SURFACE_IOS_IPSWS` select the workspace, machine and extraction cache. A read-only check requests a guest frame and the accessibility tree, then prints only the version, resolution and layer count. It never taps or types. During setup, the dashboard tracks extracted bytes, ETA when measurable and guest installation stages. Allocated disk space includes existing data and is not an estimate of time remaining.

The saved iPhone still needs the pinned vphone runtime. Provisioning stays in [the iPhone launcher](scripts/ios-vm.sh), which uses the standalone app for new dashboard launches and checks. To use the previous server set `SURFACE_IOS_APP=rust` when calling that script. That option requires the compiled Rust binary.

Android uses the installed Android platform tools. Set `SURFACE_ADB` to the adb executable or `off`. Android virtual devices use the installed SDK emulator. The Samsung command uses the existing Galaxy emulator and refuses to initialize missing writable state. The phone commands do not download firmware or create VM disks.

## Implementation

- [httpd.py](surface_app/httpd.py) serves HTTP, loopback authorization and WebSocket snapshots. [application.py](surface_app/application.py) manages independent sessions and chat checkpoints.
- [simulator.py](surface_app/simulator.py) interprets JSON specs, screen changes, scripted actions, form fields, storage and layout. [importers.py](surface_app/importers.py) reads a static subset of JSX and SwiftUI. Kotlin and unknown views are placeholders.
- [pixels.py](surface_app/pixels.py) provides a portable RGBA preview, PNG codec and pixel comparisons. The web simulator uses Canvas 2D and system fonts. Offscreen bitmap previews differ from browser text and rounded corners. The simulator does not reproduce native iOS pixels.
- [transports.py](surface_app/transports.py) speaks the local iPhone socket protocol and runs Android commands. [devices.py](surface_app/devices.py) serializes actions per phone, checks claims, hides password values and keeps device notes. [machines.py](surface_app/machines.py) locates saved guests and reports setup progress.

The standalone path does not yet implement every legacy function. The old WebAssembly painter, animation timing, some advanced layout, app and emulator management, external chat mirroring, historical chat format and auto-restart policy remain in the Rust implementation. The separate React Native host and social dashboard are unchanged. The agent is `surface agent`, in Rust. Neither phone hypervisor is replaced.

## Checks

```sh
python3 -B -S surface run --script examples/condo/check-ticket.json
python3 -B test_surface.py -v
python3 -B scripts/test-server.py ./surface -v
python3 -B scripts/test-ios-progress.py -v
```

The existing optional Node fixture can exercise a synthetic iPhone without a guest. Run `node scripts/test-ios-vm.cjs ./surface`. Its `--browser` flag additionally requires Playwright and a compatible browser. Use `scripts/ios-vm.sh check` to verify an actual booted guest.

Run `python3 -B scripts/test-frame-history.py -v` for recorded layouts and `node scripts/test-workspace.cjs` with Playwright for browser coverage. The optional `sh scripts/test-builds.sh` compiles the tiny fixture sources with javac, D8 and the iPhoneOS SDK. It creates temporary test archives with the expected member paths. These archives are not installable apps.
