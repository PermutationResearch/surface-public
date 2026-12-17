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

  createInstance(type, props) {
    return { type, props, children: [] };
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
  finalizeInitialChildren: () => false,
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
  commitMount: noop,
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
  "overflow",
]);

// Surface takes padding in points only, so "10%" is reported, not sent.
const supported = (key, value) =>
  STYLE_KEYS.has(key) && !(key.startsWith("padding") && typeof value !== "number");

function convertStyle(raw, dropped) {
  const style = {};
  for (const [key, value] of Object.entries(StyleSheet.flatten(raw))) {
    if (value == null) continue;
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

function toSpec(node, dropped, tag) {
  if (node.text != null) return null;
  const props = node.props || {};
  const spec = { type: node.type };
  const style = convertStyle(node.type === "Image" ? pictureStyle(props) : props.style, dropped);
  if (Object.keys(style).length) spec.style = style;

  const id = tag(node);
  if (id) spec.testID = id;
  else if (props.testID) spec.testID = props.testID;
  if (props.accessibilityLabel) spec.label = props.accessibilityLabel;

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
      .map((child) => toSpec(child, dropped, tag))
      .filter(Boolean);
    if (children.length) spec.children = children;
  }
  return spec;
}

export function serialize(container, name = "RNApp", tag = () => null, os = "surface") {
  const dropped = new Set();
  const roots = container.children.map((child) => toSpec(child, dropped, tag)).filter(Boolean);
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
  }
  return { app, droppedStyles: [...dropped] };
}
