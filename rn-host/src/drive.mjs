#!/usr/bin/env node
// Drive a live screen through a sequence of events and print every frame's
// spec, so a before/after can be rendered in Surface.
//
//   node src/drive.mjs examples/Tickets.jsx "press:New request" "press:New request"
//   node src/drive.mjs examples/Search.jsx "type:f0=leak"
//
// Events: press:<id|label>   type:<id|label>=<text>
import { pathToFileURL } from "node:url";
import { loadScreen } from "./render.mjs";
import { Session } from "./session.mjs";

if (import.meta.url === pathToFileURL(process.argv[1] || "").href) {
  const [path, ...events] = process.argv.slice(2);
  if (!path) {
    console.error('usage: drive.mjs <screen.jsx> ["press:<id|label>" "type:<id|label>=<text>" ...]');
    process.exit(1);
  }
  const [name, Component] = await loadScreen(path);
  const session = new Session(name, Component);
  const frames = [{ event: "mount", ...session.spec() }];
  for (const ev of events) {
    if (ev.startsWith("press:")) {
      frames.push({ event: ev, ...session.press(session.resolve(ev.slice(6))) });
    } else if (ev.startsWith("type:")) {
      const m = /^type:([^=]+)=(.*)$/s.exec(ev);
      if (!m) throw new Error("bad type event: " + ev);
      frames.push({ event: ev, ...session.type(session.resolve(m[1], true), m[2]) });
    } else {
      throw new Error("unknown event: " + ev);
    }
  }
  console.log(JSON.stringify(frames, null, 2));
}
