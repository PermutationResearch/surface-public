// A live React Native screen. The React tree stays mounted; press() and type()
// run the real handlers, React re-renders in place, and spec() lowers the new
// tree to a Surface AppSpec. This is what turns the snapshot (Phases 1–2) into
// a running app: tap "New request" and the next spec shows the updated count.
import React from "react";
import { createRoot, run, scrollTaps, serialize, textOf, update } from "./reconciler.mjs";
import { System } from "./system.mjs";

// We flush renders ourselves; we are not a test runner.
globalThis.IS_REACT_ACT_ENVIRONMENT = false;

// The answers to a permission pop-up, left to right.
const ANSWERS = [
  { id: "system-deny", label: "Don't Allow", allow: false },
  { id: "system-allow", label: "Allow", allow: true },
];

function dialogTitle(app, { permission }, os) {
  if (permission === "bluetooth") {
    return os === "android"
      ? `Allow ${app} to find, connect to, and determine the relative position of nearby devices?`
      : `${app} would like to use Bluetooth`;
  }
  return `Allow ${app} to use ${permission}?`;
}

// The pop-up over the dimmed screen, as the phone's own UI would draw it.
function withDialog(body, title) {
  const button = ({ id, label }) => ({ type: "Button", testID: id, text: label, style: { flex: 1 } });
  return {
    type: "View",
    style: { flex: 1 },
    children: [
      body,
      {
        type: "View",
        testID: "system-dialog",
        style: {
          position: "absolute", top: 0, right: 0, bottom: 0, left: 0,
          justifyContent: "center", padding: 40, backgroundColor: "#00000088",
        },
        children: [
          {
            type: "View",
            style: { padding: 20, gap: 20, backgroundColor: "#ffffff" },
            children: [
              { type: "Text", text: title, style: { fontSize: 17, color: "#191a1d" } },
              { type: "View", style: { flexDirection: "row", gap: 12 }, children: ANSWERS.map(button) },
            ],
          },
        ],
      },
    ],
  };
}

// The views around a node, outermost first, or null when it is not on screen.
function around(parent, node) {
  for (const child of parent.children ?? []) {
    if (child === node) return [parent];
    const path = around(child, node);
    if (path) return [parent, ...path];
  }
  return null;
}

const ONLY_HID = "The press only hid the keyboard, as on a phone. Press again.";

function delay(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export class Session {
  constructor(name, Component, system = new System(), options = {}) {
    this.name = name;
    this.system = system;
    this.delayMs = options.delayMs ?? 0;          // fixed delay before each input action
    this.delayJitter = options.delayJitter ?? 0;  // extra random 0..jitter ms
    const { container, root } = createRoot();
    this.container = container;
    this.root = root;
    this.ids = new WeakMap(); // instance → stable id, kept across re-renders
    this.byId = new Map(); // current id → instance, rebuilt each spec()
    this.counter = 0;
    this.note = null; // what the last event did that its sender may not expect
    this.errors = []; // what async handlers and native listeners failed with, latest last
    system.report = (error) => this.report(error);
    container.focus = (field) => system.keyboard.focus(field);
    container.focused = () => system.keyboard.field;
    update(root, React.createElement(Component));
  }

  async pause() {
    if (this.delayMs <= 0 && this.delayJitter <= 0) return;
    const extra = this.delayJitter > 0 ? Math.floor(Math.random() * this.delayJitter) : 0;
    await delay(this.delayMs + extra);
  }

  // Unmount the screen so its effects clean up and its timers stop.
  close() {
    update(this.root, null);
    this.system.close();
  }

  report(error) {
    this.errors.push(String(error?.message ?? error));
    this.errors = this.errors.slice(-20);
    console.error(`${this.name}: a handler failed:`, error);
  }

  idFor(instance, field) {
    let id = this.ids.get(instance);
    if (!id) {
      id = (field ? "f" : "b") + this.counter++;
      this.ids.set(instance, id);
    }
    return id;
  }

  // Serialize the current tree, assigning ids to interactive nodes and
  // recording them so events can target them by id.
  refresh() {
    const { keyboard } = this.system;
    if (keyboard.field && !around(this.container, keyboard.field)) run(() => keyboard.gone());
    this.byId = new Map();
    const interactive = [];
    const tag = (node) => {
      const props = node.props || {};
      const field = node.type === "TextInput";
      const toggle = node.type === "Switch";
      const pressable = typeof props.onPress === "function" || node.type === "Button" || toggle;
      if (!field && !pressable) return null;
      const id = this.idFor(node, field);
      this.byId.set(id, node);
      interactive.push({
        id,
        kind: node.type,
        testID: props.testID ?? "",
        label: props.title ?? props.accessibilityLabel ?? textOf(node),
        pressable,
        field,
        ...(toggle && { value: Boolean(props.value) }),
        ...(field && { focused: keyboard.field === node }),
        disabled: Boolean(props.disabled) || props.editable === false,
      });
      return id;
    };
    const { app, droppedStyles } = serialize(
      this.container, this.name, tag, this.system.os, keyboard.field ? this.idFor(keyboard.field, true) : "",
    );
    const up = keyboard.metrics;
    const rest = {
      keyboard: up && { y: up.screenY, h: up.height, return: keyboard.returnKey },
      note: this.note,
      droppedStyles, errors: [...this.errors], missing: [...this.system.missing],
    };
    const { dialog } = this.system;
    if (!dialog) return { app, interactive, dialog: null, ...rest };

    // A pop-up covers the app: until it is answered, only its buttons work.
    const title = dialogTitle(this.name, dialog, this.system.os);
    const home = app.screens.home;
    home.body = withDialog(home.body, title);
    this.byId.clear();
    const buttons = ANSWERS.map(({ id, label }) => ({
      id, kind: "SystemButton", testID: id, label, pressable: true, field: false, disabled: false,
    }));
    return { app, interactive: buttons, dialog: title, ...rest };
  }

  notFound(message) {
    const hint = this.system.dialog ? ". A system pop-up is open: press Allow or Don't Allow first" : "";
    return new Error(message + hint);
  }

  // Run an event handler. One that throws fails the event; one that fails
  // later, after an await, is kept in `errors` for the next reads.
  fire(fn, arg) {
    let result;
    run(() => {
      result = fn(arg);
    });
    if (typeof result?.then === "function") result.then(undefined, (error) => this.report(error));
  }

  // Read the tree now: a timer or a fetch may have re-rendered it since the
  // last event.
  spec() {
    return this.refresh();
  }

  // The props of an element that is on screen and accepts input.
  target(id) {
    const { interactive } = this.refresh();
    const node = this.byId.get(id);
    if (!node) throw this.notFound("no such element: " + id);
    if (interactive.find((e) => e.id === id).disabled) throw new Error(id + " is disabled");
    return node.props;
  }

  // Whether a touch on this element only puts the keyboard away: a scroll view
  // takes it, unless the app says otherwise. Another field just gets the focus.
  onlyHides(node) {
    return this.system.keyboard.metrics != null
      && around(this.container, node).some((view) => view.type === "ScrollView" && scrollTaps(view.props) === "never");
  }

  press(id) {
    if (this.delayMs > 0 || this.delayJitter > 0) {
      this.pause().catch(() => {});
    }
    this.note = null;
    const answer = this.system.dialog && ANSWERS.find((a) => a.id === id);
    if (answer) {
      this.system.answer(answer.allow);
      return this.refresh();
    }
    const props = this.target(id);
    const node = this.byId.get(id);
    if (node.type === "TextInput") {
      run(() => node.focus());
      return this.refresh();
    }
    if (this.onlyHides(node)) {
      run(() => this.system.keyboard.dismiss());
      this.note = ONLY_HID;
      return this.refresh();
    }
    if (node.type === "Switch") {
      if (typeof props.onValueChange === "function") this.fire(props.onValueChange, !props.value);
      return this.refresh();
    }
    if (typeof props.onPress !== "function") throw new Error(id + " has no onPress");
    this.fire(props.onPress, { nativeEvent: {} });
    return this.refresh();
  }

  type(id, text) {
    if (this.delayMs > 0 || this.delayJitter > 0) {
      this.pause().catch(() => {});
    }
    this.note = null;
    const fn = this.target(id).onChangeText;
    if (typeof fn !== "function") throw new Error(id + " has no onChangeText");
    const node = this.byId.get(id);
    run(() => node.focus());
    this.write(node, String(text));
    return this.refresh();
  }

  // Convenience for credential entry: focuses then writes, with the same delay path.
  typeCredential(id, text) {
    return this.type(id, text);
  }

  write(node, text) {
    node.typed = text;
    if (typeof node.props.onChangeText === "function") this.fire(node.props.onChangeText, text);
  }

  // Press the keyboard's return key.
  pressReturn() {
    if (this.delayMs > 0 || this.delayJitter > 0) {
      this.pause().catch(() => {});
    }
    this.note = null;
    this.refresh();
    const { keyboard } = this.system;
    const { field, returnKey } = keyboard;
    if (this.system.dialog || !field) throw this.notFound("no field has the focus");
    if (returnKey === "none") throw new Error("this keyboard has no return key");
    const { value, defaultValue, onSubmitEditing } = field.props;
    const text = value ?? field.typed ?? defaultValue ?? "";
    if (returnKey === "newline") this.write(field, text + "\n");
    else if (typeof onSubmitEditing === "function") this.fire(onSubmitEditing, { nativeEvent: { text } });
    // The handler may have moved the focus on to the next field itself.
    if (returnKey === "done" && keyboard.field === field) run(() => keyboard.dismiss());
    return this.refresh();
  }

  // Resolve an event target given an id, the app's own testID or a visible label.
  resolve(target, wantField = false) {
    const { interactive } = this.refresh();
    const usable = interactive.filter((e) => (wantField ? e.field : e.pressable || e.field));
    for (const key of ["id", "testID", "label"]) {
      const hit = usable.find((e) => e[key] === target);
      if (hit) return hit.id;
    }
    throw this.notFound("no element matches: " + target);
  }
}
