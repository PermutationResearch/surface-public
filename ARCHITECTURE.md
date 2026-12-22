# Surface architecture

## Execution and rendering

- `surface-core` owns the retained tree, row and column flex subset, clipping, hit tests, animation clock, stamp encoding and software RGBA renderer. Native screenshots and WASM replay share drawing code.
- `surface-runtime` lowers JSON, JSX and SwiftUI subsets into the same element tree. JSX supports fragments, StyleSheet.create, style arrays and the resting branch of a Pressable callback. Kotlin yields a Compose stub. Unknown components render labeled stubs and appear in `missing_apis`. Surface interprets these subsets without executing app code.
- `surface-cli` owns the loopback listener and registry. A session and its optional chat share a mutex. The registry holds handles and cached summaries. The clock skips busy sessions and advances active animations at the device rate. One page, `home.html`, shows phones and sessions together. It polls, skips unchanged revisions and paints the sessions in view via `surface-wasm`, falling back to a PNG if the painter is unavailable.
- `surface-android` reads and drives real phones through `adb`: video from `screenrecord`, layers from `uiautomator`, touches from `input`. Each phone has one lock for actions, so two agents cannot mix their touches, and a frozen phone holds up nobody else. The list is refreshed while someone asks for it. A phone that stops answering stays listed with `"answering": false`.
- A crashed emulator is told from a closed one by the lock in its folder, which only a normal close removes. `surface-android` runs the command the emulator itself saved there, so nothing has to be set up. One that answers nothing for 30 seconds is closed and started without its saved state. Known phones are checked every 5 seconds when nobody is looking. Emulators keep running when Surface stops.
- `surface-optchat` stores messages, derives summaries, dispatches tools and runs scripted tasks. The condo script inspects a ticket, submits a request and sends a desk message. No language model runs in Surface.

## HTTP and WebSocket contract

Bind to a loopback IP. Public GET routes include the page, painter and health check. Use HTTP/1.1 with the bound host or localhost and its port. Browser origins must match. All API routes require `Authorization: Bearer <token>`. The token is shared by local clients. Use a separate process and storage directory for each trust boundary.

Requests have a five-second read deadline, 16 KiB headers and up to 1 MiB JSON. The diff and message routes allow 5 MiB for image payloads. Send JSON as application/json with Content-Length. The listener accepts up to 64 active connections. `GET /v1/stream` upgrades for clients that can set Authorization and emits changed session and chat summaries. Each subscriber samples the latest state without accumulating a queue of old frames.

### Sessions

- `GET /v1/capabilities` lists device profiles, components and tools. `GET /v1/apps` lists the apps a session can open. `GET /v1/sessions` lists live sessions with the agent, its last action, its cursor and `open_notes`.
- `POST /v1/sessions` accepts `{"app":"condo","device":"phone120"}` or an inline `spec`. Use `resume` with the matching app and a recording to recover logical state, including the saved device. Omit device when resuming.
- Under `/v1/sessions/{id}`, GET `screen`, `tree`, `observe`, `recording`, `stamps` or `screenshot.png`. Observe returns a single revision with screen, idle flag and tree. Each node has role, label, field value, bounds, focus, visibility and actionability. Unique test IDs yield screen-scoped keys. Structural fallback keys depend on sibling order. Numeric IDs are local to the current tree.
- POST `actions` with one action or an `actions` array of 1–1024 steps. Script shapes are checked before execution. A runtime failure stops subsequent steps and leaves earlier changes in place. A tap can reveal a scrolled target and must reach its action owner. Assertions require visible matches. Use `{"type":"tap","query":{"key":"tickets/id/ticket-t1"},"revision":0}` with the actual observed key and revision.
- Actions settle by default. For frame control use `"settle":false`, then `{"type":"wait","until":"idle","max_frames":30}` or `{"type":"wait","until":"visible","query":{"testID":"sent-title"},"max_frames":30}`. Waits advance simulated frames, up to 600.
- POST `diff?tolerance=0` with image/png, or POST `diff` with JSON containing base64 `oracle_png` and optional numeric `tolerance` from 0 to 255. Pixels differ if any channel exceeds tolerance. A missing oracle, bad PNG or size mismatch fails. Supply noninterlaced 8-bit RGBA, at most 4096 per dimension and 8,388,608 pixels.
- DELETE the session or its chat to release both. The process limits live sessions to 1024 and expires them after 30 minutes without access. Listing sessions leaves their timers alone. Having a screen selected on the page keeps it active.

### Real phones

- Actions and chat tool calls also take `agent`, the agent the screen belongs to, or `by`, someone who only acts on it. GET `log` returns what was done. GET or POST `notes`, and POST `notes/{n}` with `reply` or `done`, work as they do on phones. Notes are saved with the chat. A session without a chat keeps them while it is open.
- `GET /v1/devices` lists phones with the app in front, the agent, its last action, its cursor, `answering` and `open_notes`. `power` is `on`, `restarting` or `stopped`, and `stopped` then holds the reason. Actions on a phone that is not on fail at once.
- Under `/v1/devices/{serial}`, GET `tree`, `screenshot.png`, `log` or `video`. Video is raw H.264. Android ends a recording after three minutes at most, so ask again when it stops. Each viewer uses one of the 64 connections.
- POST `actions` with one action. The reply has `ok`, `detail`, `app` and `open_notes`. The log keeps the last 200 actions in memory, without typed text.
- POST `actions` also takes `{"agent":"a","actions":[...],"then":"look"}` with up to 50 actions. It stops at the first that fails, and `done` counts those that worked.
- Four actions change the phone itself and run like the others, under the same claim and in the same log: `permission` (`app`, `permission`, `allow`) runs `pm grant` or `pm revoke`, `location` (`lat`, `lon`) asks the emulator for `geo fix`, `display` (`dark`, `font_scale`, `rotation`) sets night mode, the text size and `wm user-rotation`, and `erase_app` (`app`, `"sure": true`) runs `pm clear`. `crates/surface-android/src/controls.rs` builds each line and reads the answer.
- GET `look` returns a number and the screen as short numbered lines. An action may use `n` and that `look` as its target, and is refused when the screen may have changed since. That includes a touch on a text field, as its keyboard can move every line: only typing into that same line still works after it.
- POST `restart` with `{}` starts a stopped phone again. It is an error when the phone is on. POST `stop` closes an emulator and saves its state.
- GET `slim` says what is switched off. POST `slim` with `{"keep":["maps"],"restart":false}` switches apps off, and with `{"on":false}` switches the same ones on again. The list is stored on the phone, in the global setting `surface_slim`, before anything changes.
- `GET /v1/phones` lists the emulators made on this computer and its free memory. POST `{"name":"Pixel_A","slim":true}` starts one, and makes it when it is new. `force` skips the memory check.
- POST `/v1/devices/claim` with `{"agent":"a","seconds":60}` returns a phone nobody uses and refuses other agents on it. Each action renews the claim, and the claim lasts at least as long as the action does. A phone that drops off and comes back before the claim ends still belongs to that agent. POST `release` with the agent ends it, also while the phone is away, and is an error (409) when another agent has the phone. People using the page are never refused.
- `GET /v1/metrics` gives actions, failures, crashes, freezes, response times, memory and load per phone, in Prometheus's text form. They start at zero with Surface.
- GET or POST `notes`, and POST `notes/{id}` with `done` or `reply`. Notes are saved to `phones/<phone>.json` in the storage directory before the reply, and are read again when the phone or Surface comes back.

### Chats and recovery

POST `/v1/chats` with session options and an optional `budget` of 1–256 items, default 8. Keep the returned chat ID. Under `/v1/chats/{id}` use GET `view` for structured items, GET `log` for raw lines and POST `zoom` with `{"id":0,"n":1}` to retrieve a leaf. Larger valid ranges split into two child lines. Structured zoom uses `{"direction":"in","lo":0,"hi":2}` or `{"direction":"out"}`. The upper endpoint is exclusive.

POST `messages` with `{"text":"note"}` or `{"tool":"surface.inspect","input":{}}`. A tool result is under `output`. Screenshot results include `png_base64`, omitted from history. POST `subagents` with `{"task":"ticket"}` for the scripted demo. Check `report.ok` for its result.

Each append updates completed power-of-two summary ranges. Both views reuse those aggregates. Raw `id+n|text` output has a 64 KiB ceiling. Each disk-backed chat retains previews, offsets and facts in memory proportional to message count, up to 65,536 messages of at most 1 MiB each. An in-memory chat also limits message text to 16 MiB. Full leaf zoom reads the original record. The optional `SURFACE_OPTCHAT_URL` mirror sends message lines over plain HTTP synchronously within the session and provides best-effort delivery.

The chat directory holds authoritative daily JSONL in `main/`, derived exports in `tree/` and a logical session checkpoint in `session.json`. POST `/v1/chats` with `{"restore":"<saved chat ID>"}` after close or restart. Recovery rebuilds summaries from the main log. A last record that was cut off while it was written is dropped, as nobody was told that it is saved. Any other damaged record is an error. Checkpoints retain navigation, device, fields, focus, scroll offsets, memory, storage and up to 1024 actions or 1 MiB of action history. Check `dropped_actions` for truncation. Fades restart settled. The checkpoint and log are separate writes, so an interrupted operation can leave them out of sync. Old logs without checkpoints remain on disk. Closing a session preserves its files.
