# How Surface compares with an iPhone

Measured on 17 December 2026 against iOS 26.5 in Xcode's Simulator, on an
iPhone 16e (390 by 844 units, 3 pixels to a unit). **No real iPhone has been
compared.** The simulator runs iOS's own UIKit and fonts on the Mac's hardware,
so sizes and places should carry over, but that is untested.

## Where it stands

A pixel is off when a colour channel is more than 12 of 255 away, as for
Android. Each screen has 329,160 pixels.

| Screen | Before this work | Now | What it is |
| --- | --- | --- | --- |
| `Feed` | 10 | 10 | photo feed |
| `Shapes` | 79 | 79 | boxes, borders, pictures |
| `Account` | 81,087 (24.63%) | 76 (0.02%) | form with switches and buttons |
| `Inbox` | 13,773 (4.18%), with most fixes in | 193 (0.06%) | message list |
| `Booking` | did not open | **431 (0.13%)** | booking page |
| `Reply` | keyboard not shown | 0 of the 198,510 above the keyboard | message thread, keyboard up |
| `Signup` | keyboard not shown | 163 (0.08%) of the 209,040 above it | code to type in, number pad up |
| `Parts` | 43,960 (13.36%) | 6,117 (1.86%) | one feature to a band, hard on purpose |

**Read `Booking` as the score to expect.** Rules were worked out on all the
others, so their grades flatter Surface. `Booking` was written last and nothing
about the drawing was changed after it. It did need two things before it could
open properly: `TouchableOpacity` and `contentContainerStyle`.

`Signup` was 0.91% off at first, all of it a field that ignored `textAlign`. The
room it makes for the keyboard was right the first time.

Places, on `Account`, against what iOS's accessibility tree says: all 10 texts
are within a unit on every side, and the centres of all 6 controls within 0.46 of
a unit. That tree is read to about half a unit, so this is as close as it can tell.

| | Surface | Simulator |
| --- | --- | --- |
| Memory | 23 MB, the server with one session | about 1.6 GB, 206 processes added up |
| Reading the screen's elements | 0.4 ms | not measured |
| A picture, as PNG over HTTP | 16.5 ms | not measured |

The simulator's figure counts memory its processes share more than once, so it
is too high. Surface's leaves out Node, which runs the React Native screen.

## 1. The method

Change one thing, then run all of these again. Stop when a step gets worse.

1. **Same source, both sides.** One unchanged screen runs in Expo Go and in
   Surface. Nothing is adjusted for either.
2. **Pictures.** `shoot-ios.sh` photographs the phone once two pictures in a row
   are the same. The 1170 by 2532 picture is averaged 3 to 1. Two numbers count:
   the share of pixels off, and the mean error.
3. **By part.** `grade --parts` gives each `testID` its own count, so a
   difference has one cause. `Parts.jsx` has 16.
4. **Layout.** Every text and control is paired with iOS's accessibility tree,
   `unit = tap point × 390 / screen width in tap points`. What counts is the
   furthest side and the furthest centre. A picture can be close while a control
   is out of reach, so this is a separate test.
5. **Movement.** `ios-probe.sh` prints a list's place on each frame of a flick.
   Surface has to rest where iOS rests.
6. **Numbers from iOS itself.** `ios-probe.sh` asks UIKit for bars, keyboards,
   controls and colours. Do not read these off a picture.
7. **A new screen each time.** Grade it before fixing anything it shows. After
   that it is a regression test, not a score.

```bash
cd grade-app && npm install && cd ..
bash grade-app/shoot-ios.sh Parts /tmp/parts.png
node src/render.mjs examples/feed/Parts.jsx ios > /tmp/parts.json
SURFACE_ASSETS=$PWD/examples/feed cargo run -p surface-runtime --example grade -- \
  /tmp/parts.json /tmp/parts.png /tmp/out --at 0,0 --scale 3 --parts
bash grade-app/ios-probe.sh
```

`grade-app/Keyboards.jsx` logs the keyboard of every kind of field. If none comes
up, the simulator has been given a hardware keyboard: turn off I/O, Keyboard,
Connect Hardware Keyboard.

## 2 and 3. The gaps, and the smallest fix for each

Closed, in the order they were:

| Gap | Fix |
| --- | --- |
| Text without a style was not drawn as iOS draws it | Black, 14 units, as React Native has it |
| `Switch` stopped the screen | A 63 by 28 drawing that turns over when pressed |
| `Button` looked like Surface's | Blue words, 18 units, 8 of room |
| `SafeAreaView` left no room | 47 units on top, 34 below |
| `lineHeight`, `numberOfLines`, `opacity`, `zIndex`, least and most sizes, right-aligned text | Added. A text with a line height always takes the next phone pixel, and "…" is measured apart from the word before it |
| Fields had Surface's look | Nothing is drawn but what the style says |
| A border on one side, and hairlines | Drawn one by one, at least one phone pixel |
| `resizeMode: "contain"` | The whole picture, in the middle |
| Texts in a taller row sat a pixel low | A text's start goes down to a phone pixel and its end up, as in Yoga |
| A flick ran too far or too short | iOS's own slowing, 0.998 a millisecond. Two flicks rest within 4% |
| `TouchableOpacity`, `contentContainerStyle` | Added |
| **Keyboard** | See below |
| An unknown component stopped the screen | It is a labelled stub, and is listed as missing |

Open, most important for an agent first:

| Gap | What iOS does | Smallest fix |
| --- | --- | --- |
| **Dynamic Island and other sizes** | iPhone 17 is 402 by 874 with 62 units on top, not 47 | A small table of phones, each with its size and room, chosen when the session opens |
| **Turning the phone** | Room becomes 47 left and right, 20 below, none on top. No status bar | Swap width and height, and take the room from the same table |
| **Dark mode** | Colours read by `ios-probe.sh`, such as `#000000` behind and `#ffffff` for text | `useColorScheme` and one `scheme` in the session. Apps bring their own colours, so only defaults change |
| **Sideways scrolling** | `horizontal` is ignored, and listed as dropped | Lay the content out in a row and scroll along it |
| **Pop-ups and sheets** | `Alert` and `Modal` are missing and listed as such | Surface's permission pop-up can serve `Alert`; `Modal` is a view over everything |
| **Text in text** | A bold word inside a sentence keeps its style | Draw one line in several styles. 1,212 pixels on `Parts` |
| **Letter spacing, italic, underline** | Dropped, and listed as dropped | Core Text can do all three. About 2,000 pixels on `Parts` |
| **Shadows and transforms** | Dropped, and listed as dropped | A blurred box. Moving by whole units first, turning later. About 2,000 pixels |
| **Percent padding** | 725 pixels on `Parts` | Work it out from the parent's width |
| **Status bar** | 47 units tall, clock and battery | Leave it out. Its room is kept, and an agent reads the time elsewhere |
| **Pulling past the end of a list** | Springs back | Leave it out. A list stops at its end and rests in the same place |

### The keyboard

It is up while a field has the focus, as a plain box without keys.

| What iOS does | In Surface |
| --- | --- |
| Covers the lowest 335 units. 308 for a pad of numbers, and when both `autoCorrect` and `spellCheck` are off | The same. The state says `keyboard: {y, h, return}`, or null |
| What is under it cannot be touched | A touch there is refused, and the answer says why |
| **The first touch in a scroll view only hides it.** The button that was touched does nothing until the second | The same, and the answer says so. `keyboardShouldPersistTaps` is followed |
| A button outside a scroll view works at once, and the keyboard stays | The same |
| Return hides it, or starts a new line in a `multiline` field. Number pads have no return key | The `return` action, refused on a number pad |
| `KeyboardAvoidingView` makes room by `padding`, `height` or `position` | The same sums as React Native 0.89. The first two were graded, the third was only tested |
| `Keyboard` events, `onFocus`, `onBlur`, `autoFocus`, `ref.focus()` | The same, but the keyboard is up at once instead of after 0.38 s |

Not there:

- `automaticallyAdjustKeyboardInsets` and `keyboardDismissMode="interactive"`,
  which are listed as dropped, and `InputAccessoryView`, which is listed as missing.
- The caret and the keys.
- The keyboard of a phone on its side, 208 units.
- **The Node host does not know where things are on the screen.** It follows the
  rule for touches in a scroll view, but a `press` by name reaches a button even
  when the keyboard covers it. A Surface session does refuse it, so an agent that
  drives the host should compare the button's frame with `keyboard.y` first.

## 4. The emulator

It is the one that exists. An agent needs nothing between it and the screen but
this loop:

```
React Native source
  → Node: real React, stand-ins for `react-native`          rn-host/
  → one JSON description of the screen
  → Rust: layout, then drawing on the phone's pixels        surface-core
  → a session: focus, scroll, revision, what is pending     surface-runtime
  → HTTP: observe, act, screenshot                          surface-cli
       ↑                        │
       └──────── the agent ─────┘
```

- **Input** names an element (`testID`, label or text), and falls back to a
  place in units. A place on a phone is `units × pixels to a unit`.
- **State** is the tree with frames, the focus, and a `revision` that changes
  when the screen does. Read this first; it costs far less than a picture.
- **Picture** only when the tree cannot answer, or to grade.
- **Phones are data.** Size, safe area, keyboard height and colours belong in one
  table, filled in by `ios-probe.sh`. iOS gets no code of its own per phone.
- **Nothing is dropped in silence.** A style or API that Surface lacks is listed
  with the screen. An agent should trust a screen less when that list has entries.

It runs a React Native app's source. It cannot run an App Store app, native Swift
or a native module. Those need the simulator or a phone.

## 5. Done enough

| Test | Needed | Now |
| --- | --- | --- |
| A screen not seen before, pixels off | at most 0.5%, on three in a row | 0.13%, on one |
| The centre of every control | within 2 units of iOS | 0.46, on one screen |
| Every text | within 1 unit on each side | yes, on one screen |
| A flick comes to rest | within 5% of iOS | within 4%, on two |
| Dropped styles and missing APIs | always listed | those found so far are |
| The keyboard | covers what it covers on iOS, and touches do the same | yes, on two screens |
| One script of 20 steps on both, same end | 20 of 20 | **not tried** |
| A real iPhone | the first three tests again | **not tried** |
| Memory | under 50 MB a session | 23 MB, without Node |

So it is good enough today for an agent to read a React Native screen, tap on it
and fill in a form with the phone upright. It is not yet good enough to stand in
for a real iPhone without a check on one.
