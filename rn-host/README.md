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

On a Mac, with Xcode's iOS Simulator:

```bash
cd grade-app && npm install
CI=1 npm start -- --ios --localhost                         # installs Expo Go in the simulator, opens the feed
xcrun simctl io booted screenshot --mask=ignored phone-ios.png    # in a second terminal, once the feed shows
node src/render.mjs examples/feed/Feed.jsx ios > /tmp/feed.json   # the spec, as an iPhone's
```

Use an iPhone simulator with 3 pixels to a unit and a screen of at least 390
by 844 units. An iPhone 16e is exactly that size, and nothing of iOS covered
the box there. The box starts at the top left, so grade with
`--at 0,0 --scale 3`. `grade-app/shoot-ios.sh` does the first three steps for
one named screen.

`EXPO_PUBLIC_SCREEN=Shapes` in front of the start command shows
`examples/feed/Shapes.jsx` instead of the feed. With `CI=1` Expo does not wait
for keys and does not watch files, so stop it and start it again after a
change. If Expo Go still shows the old screen, close Expo Go in the simulator
and open the address Expo printed again with `xcrun simctl openurl booted`.
Shut the simulator down when the picture is taken.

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

Next: bundle Roboto so that Android's text can be matched. The Android
grading has not been run again since the iOS one below changed how borders and
overflow are drawn.

### Grade Apple's text

A screen opened as `ios` is sent with `font: "apple"`, and on a Mac Surface then
measures and draws its text with Core Text in the system typeface. To get the
spec of a screen as an iPhone's:

```bash
node src/render.mjs examples/feed/Feed.jsx ios > /tmp/feed-ios.json
```

`grade-app/uikit-texts.swift` makes the picture to grade that text against. It
lays out and draws a list of texts with UIKit's TextKit, as React Native does
on an iPhone, and it builds two ways:

- for the iOS Simulator, where it is iOS's own drawing and sets nothing by hand;
- for the Mac, where it needs no simulator. A Mac's lines are a little taller
  than an iPhone's and its text is thickened, so there the tool sets a line to
  2444/2048 of the font size with its baseline 1950/2048 down, and switches the
  thickening off.

`grade-app/texts-screen.mjs` writes a screen of 25 texts both as the tool's
list and as a Surface app: sizes 9 to 40, all nine weights, places off the
pixel grid, centred, coloured and wrapped text, a line break, five scripts and
emoji.

```bash
node grade-app/texts-screen.mjs /tmp/texts               # texts.json and app.json
sh grade-app/build-uikit-texts.sh ios                    # or with no word, for the Mac
xcrun simctl boot "iPhone 17"
xcrun simctl spawn booted "$PWD/grade-app/uikit-texts-ios" \
  /tmp/texts/texts.json /tmp/texts/ios.png /tmp/texts/ios-texts.json
xcrun simctl shutdown booted
cargo run -p surface-runtime --example grade -- /tmp/texts/app.json /tmp/texts/ios.png /tmp/texts/out \
  --scale 3 --texts /tmp/texts/ios-texts.json
```

The tool is done in seconds. Shut the simulator down afterwards. If a running
simulator takes all the Mac's memory within minutes, its iOS may have been
installed without its shared cache, which happens when the disk is nearly
full. `xcrun simctl shutdown all` and then
`xcrun simctl runtime dyld_shared_cache update --all` builds it, once.

Graded on macOS 26.5 against iOS 26.5 in the simulator:

| The 25 texts | Pixels off | Largest difference |
| --- | --- | --- |
| Inter | 13.79% | |
| Apple's text | 0.00%, none of 329,160 | 3 of 255, in an emoji |

- Black text is identical, pixel for pixel. Coloured text is within 1 of 255.
- iOS measured every text as wide as Surface does, and every line 2444/2048 of
  the font size tall with its baseline 1950/2048 down. A line with an emoji is
  the one exception: iOS makes it 0.03% taller, and Surface does not.
- Against the Mac build of the tool the text is identical too, but the three
  emoji are not: 484 pixels are off. A Mac sets an emoji about two phone pixels
  higher than an iPhone does at this size, and Surface follows the iPhone. Use
  the Mac build for text without emoji.

The iPhone's copy of the system typeface, `SFUI.ttf` in the simulator, was also
compared with the Mac's `SFNS.ttf`, which Surface draws with. All 1,683
characters the two share have the same outline, the same change with weight
and the same width, and the table of letter spacing by size is the same. The
line height is what differs, and Surface uses the iPhone's.

What is still open:

- **Emoji at other sizes.** The two systems have their own emoji fonts, and the
  iPhone's sits lower in the line. Surface lowers an emoji by a fortieth of its
  height, which was the closest single rule. On a screen of emoji at ten sizes
  from 9 to 40, 0.55% of the pixels are still off: at some sizes an emoji is a
  phone pixel higher or lower than on iOS.
- **A real iPhone.** The simulator runs iOS's own UIKit and fonts on the Mac's
  graphics. A picture from an iPhone has not been compared.
- Surface still draws one pixel a unit. It matches an iPhone's picture averaged
  down three to one, not its 1170 pixels across, and where one text lies over
  another the two are mixed at that one pixel.

### Grade a whole screen against iOS

A screen opened as `ios` is also sent with `pixels: 3`, and Surface then places
and draws boxes, borders and pictures on an iPhone's pixels before averaging
them down to its own. Two screens were graded against React Native 0.89 in Expo
Go on iOS 26.5, in an iPhone 16e simulator, with the commands above:

```bash
node src/render.mjs examples/feed/Shapes.jsx ios > /tmp/shapes.json
SURFACE_ASSETS=$PWD/examples/feed \
  cargo run -p surface-runtime --example grade -- /tmp/shapes.json phone-ios.png out --at 0,0 --scale 3
```

| Screen | Pixels off before | Pixels off now | Mean error now |
| --- | --- | --- | --- |
| `Feed.jsx`, the photo feed | 2.87% in Inter, 2.19% in Apple's text | 0.00%, 10 of 329,160 | 0.22 of 255 |
| `Shapes.jsx`, boxes, borders and pictures | 8.60% | 0.02%, 79 of 329,160 | 0.15 of 255 |

[How Surface compares with an iPhone](IOS.md) has the grades of four later
screens, the method, what is still missing and when it is good enough.

The feed came first. Three rules took it from 2.19% to 10 pixels. `Shapes.jsx`
was then written to check them on a screen they were not worked out on: 8.60%
of it was off, which corrected the first rule and found four more. Since then
it is no longer a screen the rules have not seen.

- **Where a box goes.** React Native moves a box's place in its parent to the
  nearest phone pixel, a half going up, and makes it as wide as lies between
  its two edges once both are on a pixel. Surface does the same sum, so a box
  29 units tall centred in a row of 44 starts 7.67 units down, not 7.5.
- **Pictures.** A phone takes each of its pixels from between the four picture
  pixels around it. Surface's own way was to average the picture pixels under
  each of its pixels, which put most of the feed's photo slightly off.
- **Round pictures.** The phone cuts a picture's round corner 0.15 of a phone
  pixel inside the line. This number was fitted on the feed's round pictures
  and held on ten more in `Shapes.jsx`, of other sizes and corners.
- **Border thickness.** A border 1.5 units thick is 5 phone pixels, not 4.5.
- **A border over a background.** The phone lays the border over the
  background on each of its own pixels. Mixing them after averaging showed the
  background through the border along the edge.
- **A border takes room.** Of four `flex: 1` boxes in a row, the one with a
  border 2 thick is 4 units wider than the others, because a box is never
  narrower than its border. Surface now gives a border room as it gives padding.
- **What sticks out shows.** A picture taller than its row runs on below it,
  and an icon past the row's end is drawn. Surface cut both off at the row. It
  now cuts only at the screen, at a scroll view and at a view with `overflow`
  `hidden` or `scroll`. Touches still stop at the edge of every view around.

The last two hold for every app, not only for a screen sent with `pixels`.

On the Mac this was measured on, a frame of the feed takes 8.3 ms drawn on the
phone's pixels and 5.4 ms on Surface's own, and a frame of `Shapes.jsx` 5.5 ms
against 5.0. Peak memory is the same either way, 17 MB for the feed.

What is still open:

- 58 of the 79 pixels are on two boxes: the corners of a border 1.5 thick, and
  the ends of a pill whose radius is more than half its height. React Native
  draws such a border as a small picture and stretches it, and Surface draws
  the curve itself. The largest difference there is 21 of 255.
- A third of the feed's pixels are not identical to the phone's, nine in ten
  of them in the photo, where the mean error is half a level of 255. The
  largest difference on the feed is 17.
- A view that cuts off what sticks out cuts along its straight edges. It does
  not round its children off at its corners.
- Borders with a different colour on each side are not drawn, and neither are
  shadows. [IOS.md](IOS.md) lists what else is missing.
- `pixels` is a whole number, so it does not fit an Android phone with 2.625
  pixels to a unit.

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
POST   /sessions/:id/return {}
GET    /sessions/:id/bluetooth
POST   /sessions/:id/bluetooth  {"action": "add", ...}
DELETE /sessions/:id
```

On an iPhone a field that gets the focus brings the keyboard up. Replies then
have `keyboard`, with where it starts, and `note`, for when a press only hid it.
[IOS.md](IOS.md#the-keyboard) has the rules.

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
- `borderRadius`, `borderWidth` and `borderColor`, on views and on images. A
  border takes room inside its box.
- `overflow`: what sticks out of a view shows, unless the view is a
  `ScrollView` or has `overflow` `hidden` or `scroll`.
- Local pictures: `import photo from "./photo.jpg"`, `require("./photo.png")` or
  `{ uri: "/full/path.jpg" }`. Surface reads PNG and JPEG files from the folder
  named by `SURFACE_ASSETS` and scales them to cover the image's box.
- A `Pressable` around other views is a plain container, as in React Native.
- The missing-API and dropped-style ledgers, printed to stderr.

## Not done yet

- **Other styles** are dropped and listed in the ledger, including percentage
  padding, min/max sizes, `lineHeight` and `opacity`. `row-reverse`,
  `column-reverse` and `wrap-reverse` lay out in normal order.
- **Overflow:** a view with `overflow: "hidden"` cuts along its straight edges
  and does not round its children off at its corners. A badge placed partly
  outside its parent is drawn, but a tap on the part outside does not reach it.
- **TypeScript screens** are not supported.
- **Pictures:** web addresses are not fetched, `resizeMode` is always cover, and
  `@2x`/`@3x` files are not picked up.
- **Text fidelity:** Surface draws Inter, not Android's font, and an iPhone's
  only on a Mac. `lineHeight` and `letterSpacing` are dropped. A `Text` inside
  a `Text` takes the outer one's weight and colour.
- **Unknown *named* imports:** the ledger catches unknown access on the default
  import; a bare `import { Something } from "react-native"` for an undefined
  `Something` still fails at transpile. Covering those needs a resolver step.
