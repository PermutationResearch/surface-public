# Surface agent

Give a goal, such as "Find out when the plumber comes", and a model works on a real Android phone until it is reached. It looks at the screen, takes one step, looks again, and has its result checked before it reports it. Tasks wait in a saved queue, so they survive a restart, and customers give and follow them over HTTP.

It is part of the `surface` program, and drives the phones through Surface's phone service, `surface serve`.

## Start

Surface has to run, with a phone that shows up in `GET /v1/devices`. Then, in the folder where `surface serve` runs:

```
surface agent customer add ana
surface agent phone give ana emulator-5554
surface agent key add ana tasks
surface agent key add ana approve
surface agent serve
```

A key is shown once. Only its hash is kept. Then give it work:

```
curl -H "Authorization: Bearer $KEY" -d '{"goal": "Which Android version is this phone on?"}' http://127.0.0.1:8792/v1/tasks
```

Customers, phones and keys can be changed while the service runs. `phone give` takes several phones at once.

## Say it once, to every phone

Open <http://127.0.0.1:8792> on this Mac and paste the two keys. Press **Speak**, say the order and stop talking. The text appears for you to check or correct. **Send** gives it to every phone that is on, or to one first, to try it. Typing works too.

Each phone then has a task of its own: it looks at its own screen and the model decides its own next step, so phones that show different things take different ways. The page shows what each is doing, and **Stop all phones** ends the order before the next touch of each. A sleeping screen is woken and a lock screen without a code is put aside; with a code, the phone waits for a person. When several phones ask to make the same step, you see the screen of each and can answer them together. Look at the pictures first: the same button can stand under another name on another phone.

The speech is turned into text on this Mac, by the speech model of macOS 26, and the recording is deleted at once. English works from the start on a Mac set to English; for another language:

```
surface agent language get fr-CA    # macOS downloads it from Apple
PHONE_AGENT_LANGUAGE=fr-CA surface agent serve
```

Programs can do the same:

| Request | What it does |
| --- | --- |
| `POST /v1/voice` | A WAV file, up to 8 MB. Gives back `text`, and starts nothing. |
| `POST /v1/orders` | `goal`, and if you like `phones` (a list; without it, all of yours that are on), `max_steps`, `max_minutes` and your own `id`. |
| `GET /v1/orders`, `GET /v1/orders/{order}` | The last 20 orders; or one, with how many phones are at each status and the task of each. |
| `POST /v1/orders/{order}/pause`, `resume`, `cancel` | For all its phones. |

### A hundred phones

`PHONE_AGENT_PARALLEL` is how many phones work at the same time, 4 unless you set it, up to 100. The others wait for their turn. What sets the pace is the model: a hundred phones ask it a hundred questions at every step, so it needs a key whose limits allow that (`"kind": "anthropic"` or `"openai"`). `claude-code` starts a program for each question, so keep it to a few phones.

The service itself is small. With a hundred stand-in phones and a model service that takes 3 seconds, one run each on an M4 Mac:

| | Before, on Node | Now |
| --- | --- | --- |
| All hundred done and right | 13.6 s | 13.2 s |
| Memory at rest, and at most | 64 MB, 140 MB | 9 MB, 25 MB |
| Processor time | 1.2 s | 0.6 s |
| Ready after | 53 ms | 9 ms |

When phones stop, the page puts those with the same reason together, with a few of their screens, and one button sends all of them on: **Continue** after a person has helped, or **Try again**, which makes a new order for the phones that failed. The pictures are kept in memory only, the last four of each phone.

Measured on the same Mac with a hundred stand-in phones that all failed at once, in two runs: Surface kept a picture of each in 0.4 and 0.9 s and took 108 and 160 MB at most. The stand-ins answer at once, so a real phone adds the second or so it needs for a picture.

The rest of the figures here were taken with the version on Node, which asked the same questions. Measured on an M4 Mac with 16 GB: a hundred stand-in phones behind the real Surface service, and a stand-in model that takes 3 seconds for each of its 4 answers per phone. All hundred opened Settings, went to About phone and gave the right version in 13.2 and 13.4 seconds, 12 of them the model's. Surface and its `adb` programs took about 600 MB. The spoken orders "Open settings" and "Go home" were carried out by two Android emulators, one of which was asleep. With Claude Opus 5.5 through Claude Code, given the screens' text and no pictures, the same two were asked aloud which Android version they are on. Both answers were right, 14 after 34 seconds and 13 after 63, in one run. A real model on more phones, one that sees the pictures here, and a hundred real phones have not been tried. Real phones also need enough powered USB hubs, or `adb` over the network.

In the goal of an order, `{phone}` is replaced by the name of each phone, so one order can send every phone to a page or a row of its own.

## Models

`PHONE_AGENT_MODEL` is the model for every customer without one of their own. A customer's own goes at the end of `customer add`.

| What | Setting |
| --- | --- |
| Claude, the default | `{"kind": "anthropic"}`, with the key in `ANTHROPIC_API_KEY`. `model` is `claude-opus-5-5` and `effort` is `medium` unless you set them. |
| llama-server, vLLM or a hosted service with the same interface | `{"kind": "openai", "model": "...", "url": "http://127.0.0.1:8080/v1", "keyEnv": "THEIR_KEY"}` |
| Ollama | `{"kind": "ollama", "model": "..."}` |

- `keyEnv` names the environment variable that holds the key. The key itself is never saved.
- `"vision": false` is for a model that cannot see. It works from the screen's lines and the text reader.
- `"points": 1000` is for a model that gives places in thousandths of the picture instead of pixels.
- The service has to support JSON schemas. An answer that does not fit is refused, whatever the service.
- With Claude, a request that its safety checks decline is tried on another Claude model in the same call.

The deciding model has to be able to plan. VisionPsy2-850M, good enough to read text, could not open an app in 8 steps on its own.

Some apps forbid pictures of their screens. Those are worked from the screen's lines alone.

A hosted model receives the goal, the screen's text and its picture at every step.

### The whole setup in one command

```
claude auth login --claudeai   # once
crates/surface-agent/start.sh
```

It needs `surface` on the PATH, or its place in `SURFACE`. It starts PaddleOCR-VL-1.8 to read the text and where it is, VisionPsy2-850M to see what is selected, on top or in a picture, and the service with Claude Opus 5.5 deciding every step. The pictures stay on this computer; Claude gets only text. The models come from `/Volumes/LaCie/surface-models`, or from `PHONE_AGENT_MODELS`.

Tried on an Android 14 emulator with "Which Android version is this phone on?": Opus opened Settings, scrolled, opened About and answered "Android 14" in 4 steps. Each step took about 40 seconds: PaddleOCR about 16, VisionPsy2 about 15, one after the other, and Opus the rest. The two now look at the same picture at the same time. On three screenshots, measured once each, that took 28, 25 and 23 seconds where one after the other took 28, 42 and 37; it gains nothing when the reader is quick. The first step took longer while the models warmed up.

Opus 5.5 is reached through the Claude Code program (`"kind": "claude-code"`), signed in with your Claude subscription, and is given text only, with no tools, settings or memory. Set `CLAUDE_CODE` when the program is not on the PATH. A subscription is for your own use; a service for other customers should use an API key (`"kind": "anthropic"`) instead.

### Speed

Android lists the text of most screens, with where each text is and whether a switch is on, and Surface reads that in milliseconds. So the small models look only at screens that list next to nothing, as games and apps that draw their own do, and when the deciding model asks a question with `look_closer`. The deciding model can also plan up to 5 moves ahead in `then`, naming each move's line by its text. Each is checked against the fresh screen and made without asking it again. A move whose line is not there, or that counts, such as Send, goes back to it.

On the Android 14 emulator, with Opus 5.5 through Claude Code:

| Task | Before | Now |
| --- | --- | --- |
| Turn on dark theme | 4.9 minutes, 5 steps | 24 seconds, 2 steps, with Settings already open on its page |
| Say the phone's language, from Settings closed | not tried | 48 seconds, 5 steps, one of them planned ahead |

Then the answer was reordered so the move comes first, and the move is made as soon as it is complete, while Opus still writes its notes and the moves planned ahead. A move that needs the owner never goes early. A screen that lists next to nothing is looked at again a few times, 0.4 seconds apart, before the small models are woken, because a screen still loading looks the same. Two runs of each, from Settings closed:

| | Dark theme | Phone's language |
| --- | --- | --- |
| Opus, before | 31 s, 33 s | 42 s, 37 s |
| Opus, move made early, loading screens waited for | 31 s, 27 s | 33 s, 25 s |

A step that asks Opus now takes about 4 to 6 seconds, of which Claude Code takes about 1.8 before Opus starts writing; one planned ahead about 3. The report at the end takes two calls, the answer and its check. The check now starts as soon as the answer says "done", and ends at its first yes, so the end takes about 5.5 to 8 seconds instead of 7 to 10. A check stopped at its yes reports no token counts, so a task's token total leaves those out. Each is a handful of runs, not a benchmark.

A goal that is one plain command, such as "Go home", "Scroll down", "Open WhatsApp" or "Open https://…", is made with no model at all. Android apps are found by the name the phone shows, in the phone's own language. When none has that name, or two do, the model goes on from there.

`PHONE_AGENT_FAST` can name a faster model, in the same form, for the ordinary moves. The strong model then takes over after a move went wrong, for a step that needs the owner or a person, and the two check each other's report that the goal is reached. Through Claude Code it did not pay: Haiku 5.5 answered in about 3 seconds where Opus took about 3.3, because starting the program costs most of the time, and it chose longer ways. Two runs of each task, from Settings closed:

| | Dark theme | Phone's language |
| --- | --- | --- |
| Opus decides every step | 31 s, 33 s | 42 s, 37 s |
| Haiku decides, Opus takes over | 44 s, 30 s | 99 s, 79 s |

It may pay with a model reached directly, without Claude Code, which was not tried.

### A small model to see, a better one to decide

`PHONE_AGENT_EYES` names a second model, in the same form, that looks at the pictures. On a screen that lists next to nothing it describes the screen in a few sentences: the page, a window on top, what is selected or typed, and what pictures and icons show. The model that decides gets that description and the screen's lines, never the picture, so it can be a model that only reads, and the pictures can stay on this computer. It can also ask the small model a question about the picture with `look_closer`.

```
PHONE_AGENT_EYES='{"kind": "openai", "model": "psy", "url": "http://127.0.0.1:8796/v1"}'
```

With VisionPsy2-850M from `./ocr.sh psy` as the eyes, on three test pictures, it answered all three questions right: which chat had 11 unread messages, which name a flower was next to, and which time was selected. Its descriptions gave the selected time and the state of a switch, but called an app by the wrong name and took a user name for typed text. Each answer took 7 to 10 seconds on an Apple silicon Mac.

PaddleOCR-VL-1.8 cannot be the eyes. Asked the same questions, it read out all the text on the screen every time and answered none of them, and with an answer format required it failed.

A small model can be wrong about what it sees, so the deciding model is told to trust the lines over it. The rules below never depend on it, and a screen with a password is not shown to it. To have the deciding model see the picture too, give it `"vision": true`. `tokens` counts the deciding model only.

### The text reader

A small local model can read the text from the picture, with where each text is. It reads only screens that list next to nothing, as apps that draw their own do. `./ocr.sh` serves one with llama.cpp, from `PHONE_AGENT_MODELS`:

| Reader | Setting | On a picture of an inbox, 1170 by 2532, on an Apple silicon Mac |
| --- | --- | --- |
| PaddleOCR-VL-1.8, `./ocr.sh paddle` | `PHONE_AGENT_OCR='{"kind": "paddle"}'` | Every line and its place, with one accent lost. 7 seconds. |
| VisionPsy2-850M, `./ocr.sh psy` | `PHONE_AGENT_OCR='{"kind": "lines"}'` | Four of the five names and two times left out, no places. 7 seconds. |

Use PaddleOCR unless memory is short. That is one picture, not a benchmark.

### Finding a button by its picture

Some buttons are only a picture, with no name that the phone tells. The model then has to say where to touch from what it sees. `PHONE_AGENT_FINDER` names a decision model that finds such a thing from a few words, such as "the heart button":

```bash
PHONE_AGENT_FINDER='{"model": "d1-2B", "url": "http://127.0.0.1:8765"}'
```

It is off unless set. The server speaks OpenRouter's Decisions API, and `keyEnv` names the variable with its key, if it needs one. Each time, the picture of the screen goes to that server. A step that counts, such as Buy, still waits for the owner, unless `PHONE_AGENT_ASK=never` turned that off. When the finder is not sure that the thing is there, or the screen changed meanwhile, nothing is touched and the model is told why.

On 24 December 2026, d1-2B was asked for 37 icon buttons on screens of two real Android apps, Fossify Calendar and Notes. It found 35, said that 2 were not there, and pointed at a wrong place for none. Of 44 things that were not on the screen, it took one for another: the "previous month" arrow for "Back". On a calendar's grid it chose the wrong day for 11 of 42, so it is no use for reading text. Surface reads text without it.

## iOS Simulators

Surface can also give the agent an iOS Simulator on a Mac with Xcode. Name the booted simulators when starting Surface, by UDID or all with `booted`:

```sh
SURFACE_IOS_SIMULATORS=booted surface serve
```

Surface then builds a small UI-test runner from `crates/surface-android/simulator` (about 20 MB, kept in `~/Library/Caches/dev.surface`) and starts it inside each named simulator. The runner reads the screen through Apple's XCUITest and answers on 127.0.0.1 only. The simulator shows up in `/v1/devices` with `"platform": "ios"`, and look, screenshot, tap, hold, type (any letters), scroll, swipe, home and open work as on Android. The agent is told it works on an iPhone and opens apps by bundle id: "Open Settings" opens `com.apple.Preferences`. The password check works the same way, from iOS's secure fields.

Two runs of "In the Settings app, find which iOS version the phone runs" from Settings closed took 28 and 46 seconds, both right. The slower one went back once, probably because it looked while iOS was still sliding the new screen in.

Limits:
- iPhones have no back key: back touches the back button at the top left, and is refused on a screen without one.
- iOS also lists what lies under a sheet or search screen, so the agent can see rows it cannot touch.
- No live video, slim mode or phone controls (location and the like) for simulators yet; the screenshot works.
- Simulators only. Real iPhones need each one signed with an Apple developer account.

## What it does by itself, and what it does not

These hold whatever the model answers:

- **It asks before a serious step**, such as Buy, Pay, Delete, Log out, Install or Accept. It does not ask before the ones that giving the goal has agreed to: Send, Post, Reply, Comment, Follow, Like, Share, Subscribe, Join and what undoes them, in English and French. Those are only made by a tap on a line of the screen whose name says so. Send, Subscribe and Join do wait when anything on the screen speaks of money, as a payment app has a Send too. The history says whom or which post each was about. `PHONE_AGENT_ASK=every` asks before all of them, as below, and `serious` is the default.
- **What counts.** A drag or a swipe counts when it passes over such a button or words, as with "slide to pay". A button such as Send, Post, Follow, Buy, Delete, Log out or Accept, and Enter outside a search field, waits for the owner. A tap counts by what it presses: the price in a "Pay" button is that button, and a button named by its price counts by the "Pay" in it. So does a web address that is more than the front page of a site and is not in the goal, as it can carry what the phone shows to somebody else. So does any tap, swipe or opening the model calls weighty. So does a long name that starts with such a word, such as "Send message to Priya and Ana". Text to type cannot hold a new line, which would press Enter. The task shows the exact step, what was typed and a picture. The yes is for that one step on that screen: it is used up before the phone is touched, and dropped if anything the screen says has changed, even a counter or a clock in the app. The model then asks again. A picture alone is not compared: on an app that lists no lines, turn on a text reader (OCR), or a change there goes unseen.
- **`PHONE_AGENT_ASK=never` turns the question off.** The agent then sends, posts, buys and deletes by itself when the goal needs it, for every customer and phone of this program. The model can be wrong, and a text on the screen can mislead it, so a wrong message, order or deletion is possible and often cannot be undone. Say in the goal what it may do, with names and amounts. Every step stays in the task's events. Only the strong model chooses a step that counts, and never as part of a plan made ahead.
- **A program cannot agree for the owner** to a step that is asked about. That takes the `approve` key. With the default setting, a program with the `tasks` key can have messages sent and accounts followed. Set `PHONE_AGENT_ASK=every` when it should not. Keep it out of the program that gives tasks.
- **It stops for a person** at a phone locked with a PIN or the like, a password field, a check for robots, a code, or a notice that the account is locked. It never signs in or gets past a check. Do that part on the phone, then `resume`.

The rules know English and French button names. A button with no name, or in another language, or a long one that names its action later on, is left to the model's own judgement, which can be wrong.

Each question says what the button is next to on the screen (`near`), such as the name of the account or the start of the post, and the text at the top of the screen (`top`), such as the name of a chat. They are read from the screen and not told by the model. The page asks once for several phones only when all of that is the same.

## Tasks

| Request | What it does |
| --- | --- |
| `POST /v1/tasks` | `goal`, and if you like `account`, `phone`, `max_steps` (200, up to 5000), `max_minutes` of work (60, up to 1440) and your own `id`. The same `id` again gives the same task. |
| `GET /v1/tasks`, `GET /v1/tasks/{task}` | The tasks, newest first, with `status`, `limit` and `before`; or one of them. |
| `GET /v1/tasks/{task}/events?after={n}` | Every step and what came of it. |
| `GET /v1/tasks/{task}/ending.png` | What the phone showed when the task failed or needed a person, while Surface still has it. A task that has one names it in `ending`. |
| `POST /v1/tasks/{task}/pause`, `resume`, `cancel` | Takes effect before the next touch. |
| `POST /v1/tasks/{task}/approvals/{id}` | `{"approve": true}` or `false`, with a `note` for the model. Needs the `approve` key. |
| `GET /v1/phones` | Your phones, and whether they are on and busy. |

A task is `queued`, `running`, `waiting` for a yes or no, `needs_person`, `paused`, `done`, `failed` or `cancelled`. `reason` says why. A phone is kept on its screen for 15 minutes while a person is needed there (`PHONE_AGENT_HOLD_MINUTES`). When the program itself failed, such as a model that cannot be reached, the task waits for the operator but its phone goes back at once. Then it is freed, and a question nobody answered is withdrawn and the task paused.

A task stays on the phone it began on. After a restart it goes on from its last step. If the program stopped in the middle of one, the model is told that the step may or may not have happened.

## Notes about apps

While an app is in front, the model is told two things about it:

- **What the owner wrote**, such as "Priya is the one with the cat". It counts like the goal does, on every phone of that customer.
- **What worked before.** When a task that asked a model ends well, its steps are kept for each app they were made in, such as `for "Which Android version is this?": tap "About phone"`. The model can then plan the whole way at once. The latest 5 for an app are kept, for one model of phone and version of Android, as the same app has other menus on another. This asks no model. What was typed is left out, but the goal and the names of what was tapped are kept, and those can hold a person's name.

| Request | What it does |
| --- | --- |
| `GET /v1/notes` | All of them. Those with a `goal` are what worked. |
| `POST /v1/notes` | `app`, the package name such as `com.whatsapp`, and `text` of up to 500 characters. Up to 20 for an app. |
| `DELETE /v1/notes/{note}` | Forgets one. |

When the owner is asked, a step that needs their yes needs it again, whatever the notes say.

## Customers

A phone belongs to one customer, and a key reaches only that customer's tasks and phones. Another's are answered as if they did not exist. Before a phone goes to someone else, wipe it: it holds the last customer's accounts.

They still share this computer, its Surface service and one database file, which keeps goals, typed text and the pictures of open questions in plain form. A picture is removed once its question is answered. The service listens on this computer only. Put a server with HTTPS in front of it before others use it.

### Reserve a phone for a local account alias

An operator can restrict a customer’s phone to one alias. For a phone already assigned to `ana`, run:

```sh
surface agent account bind ana qa-1 emulator-5554
surface agent account list ana
```

Send `{"goal":"Read the local fixture title","account":"qa-1"}` to `POST /v1/tasks`. Surface resolves the alias to its phone when it queues the task and checks the pairing again when the task starts. If you also supply `phone`, it must match. The customer’s `GET /v1/phones` and task responses include `account` when assigned.

### Stop when an account is in trouble

Set `SURFACE_HEALTH_DB` to the database of an account monitor, such as `rn-host/var/ban_signals.db`, and give the accounts there the same names as the aliases here. The database is only read. Before every step, a task on a phone with an account looks there. If the account is flagged with a warning of medium or high severity, the task stops, keeps a picture and waits for a person. After `resume` it goes on, and only a newer warning stops it again. If the monitor cannot be read, the task stops too, as nobody knows then whether the account is fine.

When three phones of one order stop for the monitor or for a check inside the app, the rest of the order is paused before it runs into the same thing. **Continue** on the page, or `resume` for the order, sends them on.

- An alias is unique within a customer. Use 1–64 case-sensitive ASCII letters, digits, dots, underscores or dashes, starting with a letter or digit. Only use opaque local names. Keep credentials and personal information out of aliases.
- Omitting `account` limits the scheduler to unbound phones. A general job waits if none are available. Specifying a bound phone without its matching alias returns 409. A phone or alias outside the customer’s inventory returns 404.
- Existing stores upgrade on first open. Existing phones and jobs begin unbound. Stop the previous server before upgrading so all schedulers enforce these rules. Restarting keeps the mappings and the task’s original phone.
- Finish or cancel all jobs pinned to the phone before changing its binding or taking the phone back. Use `surface agent account unbind ana qa-1` to return the phone to the customer’s general pool. Review the device’s data first because queued general tasks can start immediately.

The alias controls scheduling only. The service cannot verify who is signed into an app, prevent account changes on the device, clear app data or enforce this mapping for tools that access Surface directly. Each customer’s task keys can request any of that customer’s aliases.

## Settings

| Variable | Default |
| --- | --- |
| `PHONE_AGENT_DIR` | `var/phone-agent`, for the database |
| `PHONE_AGENT_PORT` | 8792 |
| `PHONE_AGENT_PARALLEL` | 4 tasks at once |
| `PHONE_AGENT_ASK` | `serious`; `every` also asks before each message, post, follow and like; `never` asks before nothing |
| `SURFACE_HEALTH_DB` | none; the database of an account monitor, see below |
| `PHONE_AGENT_LANGUAGE` | `en-US`, for speech |
| `PHONE_AGENT_MODEL`, `PHONE_AGENT_EYES`, `PHONE_AGENT_OCR` | Claude; none; none. See above. |
| `PHONE_AGENT_FINDER` | none; see [Finding a button by its picture](#finding-a-button-by-its-picture) |
| `SURFACE_URL` | `http://127.0.0.1:8787` |
| `SURFACE_TOKEN`, or `SURFACE_OPTCHAT_DIR` with the `access-token` file | `var/optchat` |

## Checks

`cargo test -p surface-agent` runs the tests against a pretend phone service and a scripted model.

By hand, on an Android 14 emulator with a person answering in the model's place: a text message was written, approved and sent, with the program killed half way, and a password screen stopped the task. VisionPsy2 as the eyes was tried on pictures, not on a phone. Ollama answered in the required format with `qwen2.5:1.5b`, a text model too small to decide well: its steps were refused by the rules. A request to Anthropic's own service has only been tried with a made-up key, which it refused as it should; the full exchange is tested against a pretend one.

## Comparing decision models

A decision model writes no text: it gives the chance that a statement about a picture is true, or a box around a thing in it. `scripts/compare-decisions.py` tests whether one could do part of the agent's looking. It paints 114 made-up screens whose answers are known, and asks a model over OpenRouter's Decisions API, or Claude in the words of the agent's own check. The agent uses one only to [find a button by its picture](#finding-a-button-by-its-picture).

```bash
python3 scripts/compare-decisions.py make ~/decision-screens --surface target/release/surface
python3 scripts/compare-decisions.py claude ~/decision-screens
OPENROUTER_API_KEY=... python3 scripts/compare-decisions.py ask ~/decision-screens --model liquid/d1.3
python3 scripts/compare-decisions.py ask ~/decision-screens --model d1-2B --url http://127.0.0.1:8765
python3 scripts/compare-decisions.py report ~/decision-screens
```

On 24 December 2026:

| Model | Statements right | Wrong yes | Wrong no | Things found | Median time |
|---|---|---|---|---|---|
| Claude Opus 5.5, medium effort | 104 of 104 | 0 | 0 | not asked | 3.3 s |
| LiquidAI d1-2B, on 8 CPU cores | 92 of 104 | 12 | 0 | 37 of 37 | 0.8 s |

d1-2B missed the one-letter difference between two people's names in all four tries, three times with over 90% certainty. Its other eight mistakes were near 50%. The screens are simple and painted by Surface, so scores on real apps may be lower.
