// Which field has the focus, and the keyboard an iPhone puts up for it. The
// screen hears of it through `Keyboard`, `onFocus` and `onBlur`. A phone slides
// the keyboard in over 0.38 s; here it is up at once, so the "will" and the
// "did" events come together.
import { keyboardOf } from "./reconciler.mjs";

const SCREEN = { width: 390, height: 844 };
const at = (screenY, height) => ({ screenX: 0, screenY, width: SCREEN.width, height });

export class Keyboard {
  constructor(system) {
    this.system = system;
    this.field = null; // the instance that has the focus
    this.metrics = null; // where the keyboard is, while one is up
    this.listeners = new Map(); // event name → Set of listeners
  }

  // Give a field the focus, or take it away with null.
  focus(field) {
    const old = this.field;
    if (old === field || field?.props.editable === false) return;
    this.field = field;
    this.tell(old, "onBlur");
    this.tell(field, "onFocus");
    this.move();
  }

  dismiss() {
    this.focus(null);
  }

  // The field is no longer on the screen, so nobody is told that it lost the
  // focus, but the keyboard goes.
  gone() {
    this.field = null;
    this.move();
  }

  // What the return key does now, or null when there is no field or no key.
  get returnKey() {
    return this.field && keyboardOf(this.field.props).return_key;
  }

  tell(field, handler) {
    const fn = field?.props[handler];
    if (typeof fn === "function") this.system.call(fn, { nativeEvent: {} });
  }

  move() {
    const old = this.metrics;
    const height = this.field && this.system.os === "ios" ? keyboardOf(this.field.props).height : 0;
    if ((old?.height ?? 0) === height) return;
    this.metrics = height ? at(SCREEN.height - height, height) : null;
    const event = {
      duration: 383,
      easing: "keyboard",
      isEventFromThisApp: true,
      startCoordinates: old ?? at(SCREEN.height, height),
      endCoordinates: this.metrics ?? at(SCREEN.height, old.height),
    };
    const what = height ? "Show" : "Hide";
    for (const name of ["WillChangeFrame", `Will${what}`, "DidChangeFrame", `Did${what}`]) {
      for (const listener of [...(this.listeners.get(`keyboard${name}`) ?? [])]) this.system.call(listener, event);
    }
  }

  listen(name, listener) {
    if (!this.listeners.has(name)) this.listeners.set(name, new Set());
    const all = this.listeners.get(name);
    all.add(listener);
    return { remove: () => all.delete(listener) };
  }
}
