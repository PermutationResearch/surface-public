// The `react-native` a screen imports: the shared components and registry from
// index.mjs, plus the parts that differ from one simulated phone to the next.
// Each screen gets its own copy of this file.
import base from "./index.mjs";
import { systemOf } from "../../src/system.mjs";

export * from "./index.mjs";

const system = systemOf(import.meta.url);
const android = system.os === "android";

export const Platform = {
  OS: system.os,
  Version: { ios: "18.0", android: 35 }[system.os],
  select: (spec) => spec[system.os] ?? spec.native ?? spec.default,
};

// The thinnest line a phone can draw is one of its pixels, 3 to a unit on an iPhone.
export const StyleSheet =
  system.os === "ios" ? { ...base.StyleSheet, hairlineWidth: 1 / 3 } : base.StyleSheet;

const NAMES = [
  "ACCESS_BACKGROUND_LOCATION", "ACCESS_COARSE_LOCATION", "ACCESS_FINE_LOCATION",
  "BLUETOOTH_ADVERTISE", "BLUETOOTH_CONNECT", "BLUETOOTH_SCAN", "CAMERA",
  "NEARBY_WIFI_DEVICES", "POST_NOTIFICATIONS", "READ_CALENDAR", "READ_CONTACTS",
  "READ_EXTERNAL_STORAGE", "READ_MEDIA_AUDIO", "READ_MEDIA_IMAGES",
  "READ_MEDIA_VIDEO", "RECORD_AUDIO", "WRITE_CALENDAR", "WRITE_CONTACTS",
  "WRITE_EXTERNAL_STORAGE",
];
const RESULTS = { GRANTED: "granted", DENIED: "denied", NEVER_ASK_AGAIN: "never_ask_again" };

// Android shows one pop-up for a group of permissions.
function groupOf(permission) {
  const name = String(permission).replace("android.permission.", "");
  if (name.startsWith("BLUETOOTH_")) return "bluetooth";
  if (name.endsWith("_LOCATION")) return "location";
  return name.toLowerCase().replaceAll("_", " ");
}

const denials = new Map(); // group → how often the user refused

async function request(permission) {
  if (!android) {
    console.warn("PermissionsAndroid only works on Android.");
    return RESULTS.DENIED;
  }
  const group = groupOf(permission);
  // Android lets an app ask a second time after a refusal, and then no more.
  const refused = denials.get(group) ?? 0;
  if (refused >= 2) return RESULTS.NEVER_ASK_AGAIN;
  const result = await system.request(group, { again: true });
  if (result === RESULTS.DENIED) denials.set(group, refused + 1);
  return result;
}

export const PermissionsAndroid = {
  PERMISSIONS: Object.fromEntries(NAMES.map((name) => [name, `android.permission.${name}`])),
  RESULTS,
  request,
  check: async (permission) => android && system.permissions.get(groupOf(permission)) === "granted",
  async requestMultiple(permissions) {
    const results = await Promise.all(permissions.map(request));
    return Object.fromEntries(permissions.map((permission, at) => [permission, results[at]]));
  },
};

// The on-screen keyboard. It is up while a field has the focus, on an iPhone.
export const Keyboard = {
  dismiss: () => system.keyboard.dismiss(),
  isVisible: () => system.keyboard.metrics != null,
  metrics: () => system.keyboard.metrics ?? undefined,
  addListener: (name, listener) => system.keyboard.listen(name, listener),
};

const own = { Platform, PermissionsAndroid, StyleSheet, Keyboard };
export default new Proxy(base, {
  get(target, name) {
    if (Object.hasOwn(own, name)) return own[name];
    if (typeof name === "string" && !(name in target)) system.missing.add(name);
    return target[name];
  },
});
