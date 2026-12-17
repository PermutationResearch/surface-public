// reconciler.mjs — host config only
import Reconciler from "react-reconciler";
import { DefaultEventPriority } from "react-reconciler/constants.js";
import { StyleSheet } from "../shim/react-native/index.mjs";

const now = () => performance.now();
const noop = () => {};

function detach(parent, child) {
  const at = parent.children.indexOf(child);
  if (at >= 0) parent.children.splice(at, 1);
}

function place(parent, child, before) {
  detach(parent, child);
  const at = before ? parent.children.indexOf(before) : -1;
  parent.children.splice(at < 0 ? parent.children.length : at, 0, child);
}

const hostConfig = {
  supportsMutation: true,
  supportsPersistence: false,
  supportsHydration: false,
  isPrimaryRenderer: true,
  noTimeout: -1,
  scheduleTimeout: setTimeout,
  cancelTimeout: clearTimeout,
  now,
  getCurrentEventPriority: () => DefaultEventPriority,

  createInstance(type, props, container) {
    const instance = { type, props, children: [] };
    // What a screen can do to a field through a ref.
    if (type === "TextInput") {
      instance.focus = () => container.focus?.(instance);
      instance.blur = () => container.focused?.() === instance && container.focus?.(null);
      instance.isFocused = () => container.focused?.() === instance;
    }
    return instance;
  },
  createTextInstance(text) {
    return { text: String(text) };
  },

  appendInitialChild: (parent, child) => parent.children.push(child),
  appendChild: place,
  appendChildToContainer: place,
  insertBefore: place,
  insertInContainerBefore: place,
  removeChild: detach,
  removeChildFromContainer: detach,
  clearContainer: (container) => (container.children = []),

  shouldSetTextContent: () => false,
  finalizeInitialChildren: (_instance, type, props) => type === "TextInput" && Boolean(props.autoFocus),
  prepareUpdate: () => true,
  commitUpdate(instance, _payload, _type, _old, props) {
    instance.props = props;
  },
  commitTextUpdate(instance, _old, text) {
    instance.text = String(text);
  },

  getRootHostContext: () => ({}),
  getChildHostContext: (parent) => parent,
  getPublicInstance: (instance) => instance,
  prepareForCommit: () => null,
  resetAfterCommit: noop,
  preparePortalMount: noop,
  detachDeletedInstance: noop,
  // Only a field with `autoFocus` asks for this.
  commitMount: (instance) => instance.focus(),
};

export const reconciler = Reconciler(hostConfig);

export function createRoot() {
  const container = { children: [] };
  const root = reconciler.createContainer(container, 0, null, false, null, "", console.error, null);
  return { container, root };
}

export function update(root, element) {
  run(() => reconciler.updateContainer(element, root, null, null));
}

export function run(change) {
  reconciler.flushSync(change);
  reconciler.flushPassiveEffects();
}

export function renderToTree(element) {
  const { container, root } = createRoot();
  container.focus = (field) => (container.field = field);
  container.focused = () => container.field;
  update(root, element);
  return container;
}

const STYLE_KEYS = new Set([
  "flexDirection", "flex", "padding", "gap", "backgroundColor", "color",
  "fontSize", "width", "height", "alignItems", "justifyContent",
  "flexWrap", "flexGrow", "flexShrink", "flexBasis", "position",
  "top", "right", "bottom", "left",
  "margin", "marginTop", "marginRight", "marginBottom", "marginLeft",
  "marginHorizontal", "marginVertical", "aspectRatio",
  "paddingTop", "paddingRight", "paddingBottom", "paddingLeft",
  "paddingHorizontal", "paddingVertical", "alignSelf",
  "borderRadius", "borderWidth", "borderColor", "fontWeight", "textAlign",
  "overflow", "minWidth", "minHeight", "maxWidth", "maxHeight",
  "lineHeight", "opacity", "zIndex",
  "borderTopWidth", "borderRightWidth", "borderBottomWidth", "borderLeftWidth",
]);

// What an iPhone gives every app, in units. The keyboard and the bars are not
// drawn; only the room they leave counts here. Measured on iOS 26.5, on an
// iPhone 16e, whose screen is the 390 by 844 that Surface draws.
const SAFE_AREA = { top: 47, bottom: 34 };
const BLUE = "#007aff";

// The style React Native itself gives a component on an iPhone.
const IOS_STYLE = {
  Text: { color: "#000000", fontSize: 14 },
  TextInput: { color: "#000000", fontSize: 14 },
  ScrollView: { flexGrow: 1, flexShrink: 1 },
  Switch: { width: 63, height: 28, alignSelf: "flex-start" },
};

// A screen that is as tall as the phone has the room taken off at both ends.
// One that does not reach an edge would have less taken off on a phone.
function safeAreaStyle(style) {
  const own = StyleSheet.flatten(style);
  const pad = (side) => own[side] ?? own.paddingVertical ?? own.padding ?? 0;
  return [own, {
    paddingTop: pad("paddingTop") + SAFE_AREA.top,
    paddingBottom: pad("paddingBottom") + SAFE_AREA.bottom,
  }];
}

// An iPhone's own button: blue words in the middle of 8 units of room.
const iosButton = (props) => ({
  type: "Pressable",
  label: String(props.title ?? ""),
  children: [{
    type: "Text",
    text: String(props.title ?? ""),
    style: {
      margin: 8, textAlign: "center", fontSize: 18,
      color: props.disabled ? "#cdcdcd" : props.color || BLUE,
    },
  }],
});

// The switch, drawn from plain boxes of the sizes an iPhone has.
const iosSwitch = (props, style) => ({
  type: "Pressable",
  style: { ...style, borderRadius: 14, backgroundColor: props.value ? "#34c759" : "#c5c5c7" },
  label: `${props.accessibilityLabel ?? "Switch"}, ${props.value ? "on" : "off"}`,
  children: [{
    type: "View",
    style: {
      position: "absolute", top: 2, left: props.value ? 24 : 2,
      width: 37, height: 24, borderRadius: 12, backgroundColor: "#ffffff",
    },
  }],
});

// How much of the screen an iPhone's keyboard covers. The row of suggestions
// above the keys is missing on a pad of numbers, and when an app turns off both
// correcting and checking. Measured with grade-app/Keyboards.jsx.
const PADS = new Set(["numeric", "number-pad", "decimal-pad", "phone-pad"]);
export function keyboardOf(props) {
  const pad = PADS.has(props.keyboardType);
  const plain = props.autoCorrect === false && props.spellCheck === false;
  const submit = props.submitBehavior ?? (props.multiline ? "newline" : "blurAndSubmit");
  const keys = { submit: "submit", newline: props.multiline ? "newline" : "done" };
  return { height: pad || plain ? 308 : 335, return_key: pad ? "none" : keys[submit] ?? "done" };
}

// Surface takes padding in points only, so "10%" is reported, not sent.
const supported = (key, value) =>
  STYLE_KEYS.has(key) && !(key.startsWith("padding") && typeof value !== "number");

function convertStyle(raw, dropped) {
  const style = {};
  for (const [key, value] of Object.entries(StyleSheet.flatten(raw))) {
    if (value == null || key === "resizeMode") continue;
    if (supported(key, value)) style[key] = value;
    else dropped.add(key);
  }
  return style;
}

// React Native lays a bundled picture out at its own size, and the style goes
// on top. A style that sets only the width therefore keeps the picture's own
// height, which is what `aspectRatio` then works from.
function pictureStyle(props) {
  const source = props.source && !Array.isArray(props.source) ? props.source : {};
  const { width = props.width, height = props.height } = source;
  return [{ width, height }, props.style];
}

export function textOf(node) {
  if (node.text != null) return node.text;
  return (node.children || []).map(textOf).join("");
}

// What an iPhone's keyboard means for a field, a scroll view and a view that
// makes room for it.
function aroundKeyboard(type, props, dropped) {
  if (type === "TextInput") return { keyboard: keyboardOf(props) };
  if (type === "KeyboardAvoidingView" && props.behavior && props.enabled !== false) {
    return { avoid_keyboard: { by: props.behavior, offset: props.keyboardVerticalOffset ?? 0 } };
  }
  if (type !== "ScrollView") return {};
  if (props.automaticallyAdjustKeyboardInsets) dropped.add("automaticallyAdjustKeyboardInsets");
  if (props.keyboardDismissMode === "interactive") dropped.add("keyboardDismissMode interactive");
  const taps = scrollTaps(props);
  return {
    ...(taps !== "never" && { keyboard_taps: taps }),
    ...(props.keyboardDismissMode === "on-drag" && { drag_hides_keyboard: true }),
  };
}

// `true` and `false` are the old way to say "always" and "never".
export const scrollTaps = ({ keyboardShouldPersistTaps: taps }) =>
  ({ true: "always", false: "never" })[taps] ?? taps ?? "never";

function toSpec(node, dropped, tag, os) {
  if (node.text != null) return null;
  const props = node.props || {};
  const ios = os === "ios";
  const own = {
    Image: () => pictureStyle(props),
    SafeAreaView: () => (ios ? safeAreaStyle(props.style) : props.style),
  }[node.type]?.() ?? props.style;
  const style = convertStyle(ios ? [IOS_STYLE[node.type], own] : own, dropped);
  if (node.type === "Text" && props.numberOfLines > 0) style.maxLines = props.numberOfLines;

  if (node.type === "ScrollView" && props.horizontal) dropped.add("horizontal");
  const mode = node.type === "Image" ? props.resizeMode ?? StyleSheet.flatten(props.style).resizeMode : null;
  if (mode === "contain") style.resizeMode = mode;
  else if (mode && mode !== "cover") dropped.add(`resizeMode ${mode}`);

  const avoids = node.type === "KeyboardAvoidingView";
  const spec = { type: avoids || node.type === "SafeAreaView" ? "View" : node.type };
  if (ios) Object.assign(spec, aroundKeyboard(node.type, props, dropped));
  if (ios && node.type === "Button") Object.assign(spec, iosButton(props));
  else if (ios && node.type === "Switch") Object.assign(spec, iosSwitch(props, style));
  else if (Object.keys(style).length) spec.style = style;

  const id = tag(node);
  if (id) spec.testID = id;
  else if (props.testID) spec.testID = props.testID;
  if (props.accessibilityLabel && node.type !== "Switch") spec.label = props.accessibilityLabel;

  if (ios && (node.type === "Button" || node.type === "Switch")) return spec;
  if (node.type === "Button") {
    spec.text = props.title != null ? String(props.title) : "";
  } else if (node.type === "Text") {
    spec.text = textOf(node);
  } else if (node.type === "Image") {
    spec.src = props.source?.uri || props.src || "";
  } else if (node.type === "TextInput") {
    spec.placeholder = props.placeholder || "";
    const value = props.value ?? props.defaultValue;
    if (value != null) spec.text = String(value);
    if (id) spec.name = id;
  } else {
    const children = (node.children || [])
      .map((child) => toSpec(child, dropped, tag, os))
      .filter(Boolean);
    if (children.length) spec.children = children;
  }
  return spec;
}

export function serialize(container, name = "RNApp", tag = () => null, os = "surface", focus = "") {
  const dropped = new Set();
  const roots = container.children.map((child) => toSpec(child, dropped, tag, os)).filter(Boolean);
  const body = roots.length === 1 ? roots[0] : { type: "View", children: roots };
  // A phone's `Text` is exactly as big as its words, so Surface's own room
  // around text is switched off for these screens.
  const app = { name, entry: "home", text_inset: 0, screens: { home: { body } } };
  // An iPhone's screen is in an iPhone's typeface. Surface has it on a Mac,
  // and keeps its own on other computers. An iPhone also has 3 pixels to a
  // unit, and puts every box, border and picture on them.
  if (os === "ios") {
    app.font = "apple";
    app.pixels = 3;
    app.plain_fields = true;
    if (focus) app.focus = focus;
  }
  return { app, droppedStyles: [...dropped] };
}
