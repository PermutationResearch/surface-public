# Social Vision

A standalone Mac companion for reviewing real social posts, clips and shared browser tabs. It runs independently of Surface's simulator. Each platform has its own capture, brief, task and recent drafts.

The workspace is one zoomable canvas. Agents and screens are listed on the left, every screen sits on the canvas in the middle, and the inspector on the right shows the selected screen's agent, source, brief, draft, visual evidence and comments. **Overview** fits every screen; selecting a screen or an agent brings it into focus. Scroll to zoom, drag to pan.

## Start

From this directory run `./start.sh` and open [Social Vision](http://127.0.0.1:8791) in Chrome on this Mac. The app needs a recent macOS with Apple Vision, Swift, Node 22 or later, and Ollama running locally with `qwen2.5:1.5b`. It builds the Swift helper in `.build/`. No npm install is required for the app.

1. Select an agent or one of its screens. **New agent** adds another agent for a platform. Open the real post in another tab. Select **Share tab** and choose that tab in the browser picker. Use **Open file**, drop a clip or paste a screenshot for a static source.
2. Choose original copy, a reply or a critique. Add your target audience, tone, language and any facts the model should know.
3. **Run agent** analyzes the current source. **Run all four** applies that same source, task and brief to each platform, in sequence. Select each platform to read its output. Visual evidence shows the exact frames each draft used.
4. For ongoing review, enable automatic analysis on a shared source. It checks the picture every 15 seconds while the browser allows it and skips similar frames. Each activation stops after ten submitted views or on an error. You control scrolling and playback. Switching agents leaves existing captures active. Stop sharing on each agent when finished, or close this tab.
5. Edit a draft, copy it or export the latest ten per platform as JSON. The **Filter** button limits the canvas to your own sources, live tabs, imported files or captured frames. Comments, captures and drafts stay in the open tab; reloading clears them. An export contains briefs and drafts. Review it before sharing.

## Boundaries and evidence

Only share the specific tab you intend to analyze. Account names, private messages and other visible text may appear in extracted text or drafts. Capturing is read-only. The application has no account credentials or social platform APIs. A draft is posted only when you choose **Post from a phone** and a phone; drafts from automatic analysis are never posted by themselves. See [Phones](#phones). X drafts use a 260 UTF-16 unit editorial limit. Check the platform's own count before posting.

Qwen Heretic wrote the first version of the image hashing and shot selection module in `public/frames.mjs`. Its greedy search was corrected to reconsider earlier shots. A clip is sampled at eight positions and up to three visually distinct frames are kept. A live capture uses one current frame per request. Audio is excluded.

Apple Vision extracts text and image categories locally. The local Qwen text model receives those observations and the brief. It can misread context and make factual mistakes. This is not full temporal video understanding. The dashboard sends frames only to the loopback server, which processes them in memory. The app sends no media to Heretic. The browser grants screen access separately. A stopped share may still have an already queued draft.

## Checks

`node --test tests/*.test.mjs` runs the unit tests. With the dashboard up and Playwright with Chromium available, run `node tests/browser.cjs path/to/screenshot.png path/to/clip.mp4`. This exercises on-device inference, all four platforms, draft export, video sampling, mobile layout and the stream path using a test MediaStream in place of the browser permission picker.

With the server running, `node --test tests/http.mjs` checks link navigation and cross-origin restrictions.

## Sample screens

The 64 starter screens are labelled **Sample**. They are stock photographs placed in generic feed layouts so the canvas is not empty, listed with credits in `PHOTOS.md`. They are not live feeds. Hide them from **Settings**. Only a shared tab shows a live screen.

## Phones

**Phones** in the header opens a wall of the real Android phones plugged into this Mac. Each tile shows the phone's live screen. Select one to work on it:

- Click the screen to tap, drag to swipe, and use Back, Home, Recents and Enter.
- Type into the focused field. Android's text input takes plain ASCII; paste accents and emoji on the phone.
- Give the agent a goal. It reads the screen's accessibility elements (and the screenshot text when an app lists few), asks the local model for one action, does it, and repeats for up to 12 steps. **Stop** ends the run.
- The agent asks before a step that counts: a button such as Send, Post, Like, Buy or Delete, a button whose name does not say what it does, such as OK or an icon without a label, a swipe left or right over such a button, any swipe over words such as "slide to pay", and Enter outside a search field. **Yes** is for that one step on that screen: it is dropped if anything on the screen has changed. **No** ends the run.
- Start with `SOCIAL_VISION_ASK=0` to turn that off. The agent then sends, posts, buys and deletes without asking when it thinks the goal needs it. The small local model can be wrong, and text on the screen can mislead it, so watch the first runs and say in the goal exactly what it may do.
- **Post from a phone**, next to a draft, opens this page and has the agent start on that draft at once, on the phone you choose, signed in to your account there. For X it starts a new post. For Instagram, TikTok and YouTube first prepare the picture or clip on the phone, up to the caption; for a reply, open the post on the phone. The draft is typed exactly, with line breaks as spaces. Accents and emoji are refused, as Android's text input cannot type them. The run stops rather than type the draft or press the same button that counts twice, so look at the phone when it says so.
- Name a phone, for example by client and account. Names stay in this browser.

The same phones are also on Surface's own page, with live video, layers and notes. Setup: install Android platform-tools (`adb`), turn on USB debugging in the phone's Developer options, plug it in and accept the prompt on the phone. `SOCIAL_VISION_ADB` points at a different `adb`. `SOCIAL_VISION_PHONE_MODEL` picks another Ollama model for the agent; the default 1.5 B model handles single obvious steps and loses the thread on longer tasks.

Agents and scripts use the same bridge from the command line:

    node phones.mjs list
    node phones.mjs tree <phone>
    node phones.mjs screen <phone> out.png
    node phones.mjs act <phone> '{"type":"tap","x":540,"y":1200}'

Actions are `tap`, `swipe`, `key`, `text` and `open` (an app package). These do what they are told and ask nobody, as do your own taps on the page. Only the agent's steps wait for a yes. The rules know English and French button names, also when they are only drawn on the picture, and cover a swipe only by the words on its way: in an app where a swipe likes or deletes without saying so, stay with the phone.

Every action and agent step is appended to a Surface chat for that phone (`var/phone-chats.json` maps phones to chat IDs), so the history survives restarts; typed text is logged by length only. The wall is reachable from this Mac only, like the rest of the dashboard.

`node --test tests/phones.test.mjs` drives a stand-in `adb` (`tests/fake-adb.mjs`). On Windows its stand-in cannot be started, so run the tests on macOS or Linux. On 16 December 2026 the list, the screen, the elements, the actions and a short goal carried out by `qwen3.5:4b` were run against an Android 14 emulator on Windows. Not yet run against a physical phone.
