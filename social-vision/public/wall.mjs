// The phone wall: every connected phone live, one selected for hands-on control
// or an agent goal. Names stay in this browser; actions go through the server.
import { takeOver } from "./post.mjs";
const $ = (id) => document.getElementById(id);
const grid = $("grid");
const live = $("live");
const maxSteps = 12;
let phones = [];
let selected = null;
let running = false;
let tick = 0;

const names = JSON.parse(localStorage.getItem("phone-names") || "{}");
const label = (p) => names[p.serial] || p.model;
const states = { device: "connected", unauthorized: "waiting for approval on the phone", offline: "offline" };

async function call(path, body, signal) {
  const result = await fetch(path, body && {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
    signal,
  });
  const data = await result.json().catch(() => ({}));
  if (!result.ok) throw Error(data.error || "Request failed.");
  return data;
}

function note(text, error) {
  const item = document.createElement("li");
  item.textContent = text;
  if (error) item.className = "error";
  $("steps").append(item);
  item.scrollIntoView({ block: "nearest" });
}

function empty(title, body) {
  const box = document.createElement("div");
  box.className = "empty";
  const head = document.createElement("strong");
  head.textContent = title;
  box.append(head, body);
  grid.replaceChildren(box);
}

function draw(adb) {
  $("state").textContent = !adb
    ? "Android tools missing"
    : phones.length + (phones.length === 1 ? " phone" : " phones");
  if (!adb)
    return empty(
      "Android tools are not installed",
      "Install Android platform-tools (adb) on this Mac, then reload this page.",
    );
  if (!phones.length)
    return empty(
      "No phone connected",
      "Plug in an Android phone by USB, turn on USB debugging in its Developer options, and accept the prompt on the phone. It appears here within a few seconds.",
    );
  const known = new Map([...grid.querySelectorAll(".tile")].map((t) => [t.dataset.serial, t]));
  grid.querySelector(".empty")?.remove();
  for (const p of phones) {
    let tile = known.get(p.serial);
    if (!tile) {
      tile = document.createElement("button");
      tile.className = "tile";
      tile.dataset.serial = p.serial;
      tile.append(new Image(), document.createElement("b"), document.createElement("span"));
      tile.firstChild.alt = "";
      tile.onclick = () => select(p.serial);
      grid.append(tile);
    }
    known.delete(p.serial);
    tile.setAttribute("aria-pressed", p.serial === selected);
    tile.disabled = p.state !== "device";
    tile.children[1].textContent = label(p);
    tile.children[2].textContent = states[p.state];
  }
  for (const gone of known.values()) gone.remove();
  if (selected && !phones.some((p) => p.serial === selected && p.state === "device")) select(null);
}

let stopper = null;
// The draft that this run posts.
let draft = "";
function carry(text) {
  draft = text;
  $("draft").hidden = !text;
  $("draft").textContent = text && "Draft: " + text;
}
function select(serial) {
  if (serial !== selected) stopper?.abort();
  selected = serial;
  $("panel").hidden = !serial;
  carry("");
  $("steps").replaceChildren();
  if (serial) {
    $("name").value = names[serial] || "";
    if (serial !== live.dataset.shows) {
      // A touch on what another phone shows must not reach this one.
      live.onload = null;
      live.removeAttribute("src");
      delete live.dataset.shows;
    }
    reload(live, serial);
  }
  for (const tile of grid.querySelectorAll(".tile"))
    tile.setAttribute("aria-pressed", tile.dataset.serial === serial);
}

async function refresh() {
  try {
    const data = await call("/phones/list");
    phones = data.phones;
    draw(data.adb);
  } catch (e) {
    $("state").textContent = e.message;
  }
}

// Reload a screen only after the last one arrived, so a slow phone is never flooded.
// A screen that comes after another phone was chosen is dropped.
function reload(img, serial) {
  if (img.dataset.loading === serial || (img === live && serial !== selected)) return;
  img.dataset.loading = serial;
  const next = new Image();
  const current = () => img.dataset.loading === serial;
  next.onload = () => {
    if (!current()) return;
    delete img.dataset.loading;
    if (img === live && serial !== selected) return;
    img.onload = () => (img.dataset.shows = serial);
    img.src = next.src;
  };
  next.onerror = () => {
    if (current()) delete img.dataset.loading;
  };
  next.src = "/phones/" + serial + "/screen.png?" + Date.now();
}

setInterval(() => {
  if (document.hidden) return;
  tick++;
  if (selected) reload(live, selected);
  if (tick % 3 === 0)
    for (const tile of grid.querySelectorAll(".tile"))
      if (phones.find((p) => p.serial === tile.dataset.serial)?.state === "device")
        reload(tile.firstChild, tile.dataset.serial);
  if (tick % 4 === 0) refresh();
}, 1000);

async function act(action) {
  if (!selected) return;
  try {
    await call("/phones/" + selected + "/act", action);
    setTimeout(() => reload(live, selected), 350);
  } catch (e) {
    note(e.message, true);
  }
}

// A click taps and a drag swipes, in the phone's own pixels.
let from = null;
const spot = (e) => {
  const box = live.getBoundingClientRect();
  return {
    x: Math.round(((e.clientX - box.left) / box.width) * live.naturalWidth),
    y: Math.round(((e.clientY - box.top) / box.height) * live.naturalHeight),
  };
};
live.onpointerdown = (e) => {
  if (!live.naturalWidth || live.dataset.shows !== selected) return;
  from = { serial: selected, ...spot(e) };
  live.setPointerCapture(e.pointerId);
};
live.onpointerup = (e) => {
  if (!from) return;
  const to = spot(e);
  const { serial, ...start } = from;
  from = null;
  if (serial !== selected) return;
  if (Math.hypot(to.x - start.x, to.y - start.y) < 24) act({ type: "tap", ...start });
  else act({ type: "swipe", x1: start.x, y1: start.y, x2: to.x, y2: to.y });
};
live.onpointercancel = () => (from = null);

for (const key of document.querySelectorAll("[data-key]"))
  key.onclick = () => act({ type: "key", key: key.dataset.key });

$("typeForm").onsubmit = async (e) => {
  e.preventDefault();
  await act({ type: "text", text: $("typed").value });
  $("typed").value = "";
};

$("name").onchange = () => {
  const value = $("name").value.trim();
  if (value) names[selected] = value;
  else delete names[selected];
  localStorage.setItem("phone-names", JSON.stringify(names));
  refresh();
};

// The agent waits here for a yes or a no. Stopping the run counts as neither.
function decide(what, why, signal) {
  $("askWhat").textContent = "Let the agent " + what + "?";
  $("askWhy").textContent = why + " Check the phone's screen first.";
  $("ask").hidden = false;
  $("ask").scrollIntoView({ block: "nearest" });
  $("no").focus({ preventScroll: true });
  return new Promise((resolve, reject) => {
    $("yes").onclick = () => resolve(true);
    $("no").onclick = () => resolve(false);
    signal.addEventListener("abort", () => reject(signal.reason), { once: true });
  }).finally(() => ($("ask").hidden = true));
}

$("go").onclick = run;
async function run() {
  if (running) return stopper.abort();
  const goal = $("goal").value.trim();
  if (!goal || !selected) return $("goal").focus();
  const serial = selected;
  const history = [];
  running = true;
  stopper = new AbortController();
  $("go").textContent = "Stop";
  $("steps").replaceChildren();
  try {
    for (let n = 1; n <= maxSteps; n++) {
      let result = await call("/phones/" + serial + "/step", { goal, history, draft }, stopper.signal);
      let yes = true;
      if (result.ask) {
        yes = await decide(result.note, result.ask.why, stopper.signal);
        result = await call("/phones/" + serial + "/answer", { id: result.ask.id, yes }, stopper.signal);
      }
      history.push(n + ". " + result.note);
      note(result.note);
      reload(live, serial);
      if (result.done || !yes) break;
      if (n === maxSteps) note("Stopped after " + maxSteps + " steps. Run again to continue.");
      await new Promise((wait) => setTimeout(wait, 900));
      stopper.signal.throwIfAborted();
    }
  } catch (e) {
    if (stopper.signal.aborted) note("Stopped.");
    else note(e.message, true);
  }
  running = false;
  carry("");
  $("go").textContent = "Run agent";
}

$("limit").textContent = "Up to " + maxSteps + " steps per run";
await refresh();
const job = takeOver();
if (job) {
  if (phones.some((p) => p.serial === job.serial && p.state === "device")) {
    select(job.serial);
    $("goal").value = job.goal;
    carry(job.draft);
    run();
  } else $("state").textContent = "The phone for this draft is no longer connected. Nothing was posted.";
}
