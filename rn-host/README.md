# surface-rn-host

Render **unmodified React Native screens** into a [Surface](../) spec, by running
the screen through a custom [`react-reconciler`](https://www.npmjs.com/package/react-reconciler)
host instead of the native iOS/Android renderer.

React executes for real — hooks, state, `StyleSheet`,
conditional rendering, `.map()` over data, nested components — and the committed
host tree is lowered into the `{ name, entry, screens }` AppSpec that Surface's
`POST /v1/sessions {spec}` already accepts.

## How it fits together

```
screen.jsx  →  loader.mjs strips the JSX in memory  →  run the module (React executes)
            →  react-native shim maps <View>/<Text>/… to host tags
            →  reconciler.mjs captures the host tree
            →  serialize() → Surface AppSpec JSON → POST /v1/sessions
```

- `shim/react-native/` — stands in for the `react-native` package. Core
  components are plain string tags (`View`, `Text`, `Button`, `ScrollView`,
  `Image`, `TextInput`, `Pressable`, `FlatList`), which Surface's own `build.rs`
  already maps to widgets. Unknown imports are recorded in `missing` (the
  API ledger) and rendered as labelled Stubs rather than crashing.
- `shim/react-native-ble-plx/` — stands in for the Bluetooth library of that name.
- `src/system.mjs`, `src/bluetooth.mjs` — the simulated phone around a screen:
  permissions, pop-ups and a Bluetooth radio with fake devices.
- `src/reconciler.mjs` — the `react-reconciler` HostConfig that builds the tree,
  plus `serialize()` which converts it to the Surface spec and reports any style
  keys Surface does not yet understand.
- `src/loader.mjs` — imports a screen and the local files it uses, transforming
  the JSX in memory. Needs Node 22.15 or later.
- `src/render.mjs` — CLI: load, run, serialize, print the AppSpec.
- `src/session.mjs` — a live screen: press, type, read the current spec, close.
- `src/server.mjs` — the same over HTTP on 127.0.0.1.
- `examples/Tickets.jsx` — an ordinary RN screen that knows nothing about Surface.
- `examples/feed/Feed.jsx` — a photo feed with round avatars, pictures, line icons and
  a working like button. `scripts/make-icons.mjs` draws its icons.

## Install

`node_modules` is kept off the main disk (which is near full) on the external
drive, and linked in:

```bash
# one-time
B=/Volumes/LaCie/rn-host-build
mkdir -p "$B" && cp package.json package-lock.json "$B"/
( cd "$B" && npm ci )
ln -sfn "$B/node_modules" node_modules
```

On a machine with disk to spare, a plain `npm ci` here works too.

## Run

```bash
# print the Surface spec for a screen
node src/render.mjs examples/Tickets.jsx

# paint it to a PNG with no server; SURFACE_ASSETS is the folder its pictures are in
node src/render.mjs examples/feed/Feed.jsx > /tmp/feed.json
SURFACE_ASSETS=$PWD/examples/feed \
  cargo run -p surface-runtime --example screenshot -- /tmp/feed.json /tmp/feed.png

# or open it in a running Surface (127.0.0.1:8787)
node src/render.mjs examples/Tickets.jsx > /tmp/app.json
TOKEN=$(cat ../var/optchat/access-token)
jq '{spec: .}' /tmp/app.json \
  | curl -s -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
         --data @- http://127.0.0.1:8787/v1/sessions
```

## Grade a screen against a real phone

The same file runs on a phone through React Native itself, so the phone can
mark Surface's drawing. Show the screen on the phone in a box of 390 by 844
units, take the phone's picture, and give both to the grader:

```bash
SURFACE_ASSETS=$PWD/examples/feed \
  cargo run -p surface-runtime --example grade -- /tmp/feed.json phone.png out \
    --at 0,180 --scale 3 --texts phone-texts.json
```

`--at` is where the box starts in the phone's picture and `--scale` how many of
its pixels make one unit. The grader prints the share of pixels that are off
and the mean error, and writes both pictures and a picture of the differences
to `out`. With `--texts`, the phone's own list of texts and their places, it
also names each text that sits somewhere else or has another size.

`grade-app` is the small app that shows the feed in that box on a phone. It
runs in Expo Go, so nothing has to be compiled. `npm start` copies
`examples/feed` into it first, and the phone then runs those very files.

On Android, with a phone or an emulator that `adb` sees and has Expo Go:

```bash
cd grade-app && npm install && npm start -- --localhost    # leave it running
adb shell wm size 1170x3000 && adb shell wm density 480     # 3 pixels to a unit
adb reverse tcp:8081 tcp:8081
adb shell am start -a android.intent.action.VIEW -d exp://127.0.0.1:8081 host.exp.exponent
adb exec-out screencap -p > phone.png                       # the box starts at 0,180
adb shell uiautomator dump /sdcard/ui.xml && adb pull /sdcard/ui.xml
node texts-android.mjs ui.xml 0,180 3 > phone-texts.json
adb shell wm size reset && adb shell wm density reset
```

On a Mac, with Xcode's iOS Simulator. This part is written but has not been
run yet, because the first grading was done on a Windows PC:

```bash
cd grade-app && npm install && npm start -- --ios           # installs Expo Go in the simulator
xcrun simctl io booted screenshot phone-ios.png             # in a second terminal, once the feed shows
node src/render.mjs examples/feed/Feed.jsx ios > /tmp/feed.json   # the spec, with an iPhone's text
```

Use an iPhone simulator whose screen is at least 390 by 844 units at 3 pixels
to a unit, which is every current iPhone except the SE. There the box starts
at the top left, so grade with `--at 0,0 --scale 3`. Close Expo Go's first
note before taking the picture. iOS has no list of texts to give `--texts`,
and it draws its home bar over the bottom of a screen that is 844 units tall.

The first grading of `examples/feed/Feed.jsx`, against React Native 0.89 on
Android 14, had 63.7% of the pixels off. It found three things, and the first
two are now fixed, which leaves 15.9% off:

- React Native gives a required picture its own size unless the style sets
  one, so the 1080 by 720 photo styled `width: "100%", aspectRatio: 1` is 720
  units tall there, and the ratio then makes it 720 wide, past the screen's
  edge. Surface drew it 390 by 390. Now the host sends a picture's own size,
  and Surface keeps the ratio of a box that has both sizes, as Yoga does.
- Surface kept 4 units free around every text. React Native keeps none, so
  each text was 8 units taller and wider. The host now sends `text_inset: 0`
  with every screen, and Surface's own apps keep their 4.
- Android draws Roboto and Surface draws Inter. Texts differ in width, and a
  line of Roboto is taller on Android (14.67 units at size 11 against 13.31),
  which moves what is below the stories up by 1.4 units. This is still open.

Next: grade the same screen against iOS on a Mac, and bundle Roboto so that
Android's text can be matched.

### Grade Apple's text without an iPhone

A screen opened as `ios` is sent with `font: "apple"`, and on a Mac Surface then
measures and draws its text with Core Text in the system typeface. To get the
spec of a screen as an iPhone's:

```bash
node src/render.mjs examples/feed/Feed.jsx ios > /tmp/feed-ios.json
```

`grade-app/uikit-texts.swift` makes the picture to grade that text against. It
is UIKit itself, built for the Mac, so it needs Xcode and no simulator. It lays
out and draws a list of texts with TextKit, as React Native does on an iPhone.

```bash
sh grade-app/build-uikit-texts.sh
grade-app/uikit-texts texts.json uikit.png uikit-texts.json
cargo run -p surface-runtime --example grade -- app.json uikit.png out \
  --scale 3 --texts uikit-texts.json
```

`texts.json` lists each text of `app.json` with its size, weight and place:
`[{"text": "Follow", "size": 13, "weight": 600, "x": 16, "y": 210, "width": 358}]`,
with `"color": "#rrggbb"` and `"align": "center"` where the text has them.

Graded this way on macOS 26.5, on two screens of 37 texts in all (sizes 9 to
40, all nine weights, places off the pixel grid, centred, coloured, wrapped,
with a line break, in five scripts and with emoji):

| Screen | Inter, pixels off | Apple's text, pixels off |
| --- | --- | --- |
| 11 texts in rows | 5.68% | 0.00%, every pixel identical |
| 26 texts placed by hand | 16.52% | 0.01% |

The 19 pixels left on the second screen are where one text runs over another.
Surface mixes the two at one pixel a unit and a phone at three. Coloured text
and emoji are within 9 of 255 a channel, and black text is identical.

What this does not show:

- It is UIKit on a Mac, not an iPhone. Two things were set by hand to an
  iPhone's values, in the tool and in Surface alike: a line is 2444/2048 of the
  font size tall with its baseline 1950/2048 down, where a Mac's is a little
  taller and in whole units, and text is not thickened as a Mac thickens it
  for its own screens. Both are still to be confirmed against a picture from an
  iPhone or the iOS Simulator.
- Only text was compared. Pictures, corners and borders are drawn as before.
- Surface still draws one pixel a unit. It matches an iPhone's picture averaged
  down three to one, not its 1170 pixels across.
- A box is placed on the phone's pixels only where it holds text. Yoga does it
  for every box.

To keep a screen running and drive it, start the server and send it events. A
target is the element's `id` from `interactive`, its `testID` or its visible text.

```bash
node src/server.mjs   # http://127.0.0.1:8792, serves screens under the current directory
```

```
POST   /sessions            {"path": "examples/Tickets.jsx"}
GET    /sessions/:id
POST   /sessions/:id/press  {"target": "New request"}
POST   /sessions/:id/type   {"target": "f0", "text": "leak"}
GET    /sessions/:id/bluetooth
POST   /sessions/:id/bluetooth  {"action": "add", ...}
DELETE /sessions/:id
```

A handler that throws fails its request. One that fails later, after an `await`,
is listed in `errors` on the next reads. A bug in a timer is only logged. None of
them stops the server.

## Bluetooth

A screen that uses `react-native-ble-plx` runs on a simulated radio, with no
hardware and no real permissions involved. Nothing fails or waits at random, so
a test gives the same result every time. `examples/HeartRate.jsx` is one to try.

The first use of Bluetooth opens the phone's pop-up, drawn on the screen and
named in `dialog`. Until you press `Allow` or `Don't Allow`, the app behind it
takes no input. Create the session with `"os": "ios"` or `"os": "android"` for
screens that check `Platform.OS`. As Android, the app asks through
`PermissionsAndroid` instead.

You play the devices, by posting to `/sessions/:id/bluetooth`:

```
{"action": "add", "device": {"id": "strap", "name": "Strap 7", "services":
  {"180D": {"2A37": {"properties": ["notify"]}, "2A39": {"properties": ["write"]}}}}}
{"action": "send", "device": "strap", "service": "180D", "characteristic": "2A37", "value": [0, 72]}
{"action": "disconnect", "device": "strap"}
{"action": "remove", "device": "strap"}
{"action": "power", "on": false}
```

A device also takes `rssi`, `connectable`, `serviceUUIDs` and `manufacturerData`.
Properties are `read`, `write`, `writeWithoutResponse`, `notify` and `indicate`;
without a list, a characteristic has `read`, `write` and `notify`. A `value` is a
list of bytes or base64. `send` replies with `delivered`, the number of listeners
it reached. `GET` lists the devices, what the app listens to and what it wrote.

Not simulated: descriptors, `enable()` and `disable()`, bonding, background
scanning and real radio timing. A call to a missing method is named in the
session's `missing` list. This tests an app's Bluetooth logic, not whether it
works with a real device.

`npm test` runs the examples and the behaviour tests.

## What works today

- Real React: hooks, effects, timers, `StyleSheet`, keyed lists, nested
  components, screens split over several local `.jsx`/`.js` files, and `FlatList`
  (mapped into a ScrollView, without windowing).
- Events: `onPress` and `onChangeText` run in the live tree. Disabled buttons and
  read-only fields refuse input.
- Layout by [Taffy](https://github.com/DioxusLabs/taffy), set to follow React
  Native where it differs from CSS: `flexDirection`, `flex`, `flexGrow`,
  `flexShrink`, `flexBasis`, `flexWrap`, `alignItems`, `alignSelf`,
  `justifyContent`, `gap`, `padding` and `margin` with their per-side forms,
  `position` with insets, `width`, `height` and `aspectRatio`.
- `color`, `backgroundColor`, `fontSize`, `fontWeight` and `textAlign: "center"`,
  drawn with the Inter typeface in regular or semi-bold. A screen opened as
  `ios` is drawn in an iPhone's typeface with every weight, on a Mac.
- `borderRadius`, `borderWidth` and `borderColor`, on views and on images.
- Local pictures: `import photo from "./photo.jpg"`, `require("./photo.png")` or
  `{ uri: "/full/path.jpg" }`. Surface reads PNG and JPEG files from the folder
  named by `SURFACE_ASSETS` and scales them to cover the image's box.
- A `Pressable` around other views is a plain container, as in React Native.
- The missing-API and dropped-style ledgers, printed to stderr.

## Not done yet

- **Other styles** are dropped and listed in the ledger, including percentage
  padding, min/max sizes, `lineHeight` and `opacity`. `row-reverse`,
  `column-reverse` and `wrap-reverse` lay out in normal order.
- **Overflow:** every view clips its children, so a badge placed partly outside
  its parent is cut off at the edge.
- **TypeScript screens** are not supported.
- **Pictures:** web addresses are not fetched, `resizeMode` is always cover, and
  `@2x`/`@3x` files are not picked up.
- **Text fidelity:** Surface draws Inter, not Android's font, and an iPhone's
  only on a Mac. `lineHeight` and `letterSpacing` are dropped. A `Text` inside
  a `Text` takes the outer one's weight and colour.
- **Unknown *named* imports:** the ledger catches unknown access on the default
  import; a bare `import { Something } from "react-native"` for an undefined
  `Something` still fails at transpile. Covering those needs a resolver step.
