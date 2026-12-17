#!/usr/bin/env node
// Turn an unmodified React Native screen into a Surface spec.
//
//   node src/render.mjs examples/Tickets.jsx
//
// Pipeline: loader.mjs strips the JSX (the bundler step), the file runs for real
// so React executes with hooks/state/StyleSheet, the custom reconciler
// (reconciler.mjs) captures the committed host tree, and serialize() lowers it
// into the { name, entry, screens } AppSpec that POST /v1/sessions accepts.
import { pathToFileURL } from "node:url";
import React from "react";
import RN, { AppRegistry } from "../shim/react-native/index.mjs";
import { importScreen } from "./loader.mjs";
import { renderToTree, serialize } from "./reconciler.mjs";

// Screens register themselves in one global registry, so load them one at a
// time: otherwise two overlapping loads could pick up each other's component.
let queue = Promise.resolve();

export function loadScreen(sourcePath, { os } = {}) {
  const load = queue.then(async () => {
    AppRegistry.clearLast();
    const system = await importScreen(sourcePath, os);
    const last = AppRegistry.getLast();
    if (!last) {
      system.close();
      throw new Error("The screen never called AppRegistry.registerComponent.");
    }
    return [...last, system]; // [name, Component] registered by this load, and its phone
  });
  queue = load.catch(() => {});
  return load;
}

// `system` is the phone `loadScreen` gave the screen, which says what OS it is.
export function specFor(name, Component, system) {
  const tree = renderToTree(React.createElement(Component));
  // Only a field with the focus needs a name here: nothing else is driven.
  const tag = (node) => (node === tree.field ? "f0" : null);
  const { app, droppedStyles } = serialize(tree, name, tag, system?.os, tree.field ? "f0" : "");
  return { app, droppedStyles, missing: [...RN.missing] };
}

if (import.meta.url === pathToFileURL(process.argv[1] || "").href) {
  const path = process.argv[2];
  if (!path) {
    console.error("usage: render.mjs <screen.jsx> [ios | android]");
    process.exit(1);
  }
  const [name, Component, system] = await loadScreen(path, { os: process.argv[3] });
  const { app, droppedStyles, missing } = specFor(name, Component, system);
  console.error(
    `screen: ${name}  dropped styles: ${droppedStyles.join(", ") || "none"}  ` +
      `missing APIs: ${missing.join(", ") || "none"}`,
  );
  console.log(JSON.stringify(app, null, 2));
}
