// The phone around one screen: which OS it says it is, what the user has
// allowed, the permission pop-ups waiting for an answer, and the simulated
// hardware. Nothing here touches the real computer's Bluetooth or permissions.
import { Bluetooth } from "./bluetooth.mjs";
import { Keyboard } from "./keyboard.mjs";

export const SYSTEMS = ["surface", "ios", "android"];

const PARAM = "surface-system";
const systems = new Map(); // load number → System

// The react-native shims are loaded once per screen, with the screen's load
// number in their URL. This is how each copy finds its own phone.
export const systemOf = (url) => systems.get(new URL(url).searchParams.get(PARAM));

export function withSystem(url, load) {
  const tagged = new URL(url);
  tagged.searchParams.set(PARAM, load);
  return tagged.href;
}

export class System {
  constructor(os = "surface", load = null) {
    if (!SYSTEMS.includes(os)) throw new Error(`os must be one of ${SYSTEMS.join(", ")}`);
    this.os = os;
    this.load = load;
    this.permissions = new Map(); // permission → "granted" | "denied"
    this.dialogs = []; // open pop-ups, oldest first: { permission, answered, answer }
    this.missing = new Set(); // native calls a screen made that are not simulated
    this.report = (error) => console.error("A screen failed:", error);
    this.bluetooth = new Bluetooth(this);
    this.keyboard = new Keyboard(this);
    if (load) systems.set(load, this);
  }

  // Ask the user. Resolves to "granted" or "denied" once the pop-up is
  // answered, or straight away when the answer is already known.
  request(permission, { again = false } = {}) {
    const known = this.permissions.get(permission);
    if (known && !(again && known === "denied")) return Promise.resolve(known);
    let dialog = this.dialogs.find((d) => d.permission === permission);
    if (!dialog) {
      dialog = { permission };
      dialog.answered = new Promise((resolve) => (dialog.answer = resolve));
      this.dialogs.push(dialog);
    }
    return dialog.answered;
  }

  // The pop-up on screen now, if any.
  get dialog() {
    return this.dialogs[0] ?? null;
  }

  answer(allow) {
    const dialog = this.dialogs.shift();
    const result = allow ? "granted" : "denied";
    this.permissions.set(dialog.permission, result);
    dialog.answer(result);
    this.bluetooth.stateChanged();
  }

  // Call back into the screen. A bug there is the screen's, not the caller's.
  call(listener, ...args) {
    try {
      const result = listener(...args);
      if (typeof result?.then === "function") result.then(undefined, (error) => this.report(error));
    } catch (error) {
      this.report(error);
    }
  }

  close() {
    this.dialogs = [];
    this.bluetooth.close();
    systems.delete(this.load);
  }
}
