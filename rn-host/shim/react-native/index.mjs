// A stand-in for the `react-native` module. Unmodified app source does
// `import { View, Text } from "react-native"` and resolves to this file.
//
// Each core component is exported as a plain string tag, so JSX turns
// `<View/>` into `React.createElement("View", …)` — a host element the
// reconciler (src/reconciler.mjs) turns into a Surface node. Surface's own
// build.rs already maps these same names (View, Text, Button, ScrollView,
// FlatList, Image, TextInput, Pressable) to widgets, so the two sides agree.
import React from "react";

// Every react-native export an app touches that this shim does not define is
// recorded here by name — the missing-API ledger the roadmap calls for.
export const missing = new Set();

const host = (name) => name; // the JSX element type is the tag string itself

export const View = host("View");
export const Text = host("Text");
export const Image = host("Image");
export const TextInput = host("TextInput");
export const Pressable = host("Pressable");
// The older names for a thing to press. They differ in how they look while a
// finger is on them, which Surface does not draw.
export const TouchableOpacity = Pressable;
export const TouchableHighlight = Pressable;
export const TouchableWithoutFeedback = Pressable;
export const Switch = host("Switch");
export const SafeAreaView = host("SafeAreaView");

// The view inside is there for `behavior="position"`, which moves it.
export function KeyboardAvoidingView({ contentContainerStyle, children, ...rest }) {
  const inner = rest.behavior === "position"
    ? React.createElement(View, { style: contentContainerStyle }, children)
    : children;
  return React.createElement("KeyboardAvoidingView", rest, inner);
}

// RN's Button is a composite with a `title` prop; keep that shape.
export const Button = host("Button");

// React Native lays what is in a scroll view out in a box inside it, which
// `contentContainerStyle` styles. Without that style the box changes nothing.
export function ScrollView({ contentContainerStyle, children, ...rest }) {
  const inner = contentContainerStyle
    ? React.createElement(View, { style: contentContainerStyle }, children)
    : children;
  return React.createElement("ScrollView", rest, inner);
}

// A minimal FlatList: map data through renderItem into a ScrollView. Enough to
// render a list; windowing and the rest of the API are not implemented yet.
export function FlatList({ data = [], renderItem, keyExtractor, ...rest }) {
  const items = (data || []).map((item, index) =>
    React.createElement(
      React.Fragment,
      { key: keyExtractor ? keyExtractor(item, index) : index },
      renderItem ? renderItem({ item, index }) : null,
    ),
  );
  return React.createElement(ScrollView, rest, items);
}

export const StyleSheet = {
  create: (sheet) => sheet, // RN returns opaque ids; the objects work as-is
  flatten: (style) =>
    Array.isArray(style) ? Object.assign({}, ...style.map(StyleSheet.flatten)) : style || {},
  hairlineWidth: 1,
  absoluteFill: { position: "absolute", left: 0, right: 0, top: 0, bottom: 0 },
};

const registry = new Map();
let lastRegistered = null;
export const AppRegistry = {
  registerComponent(name, factory) {
    registry.set(name, factory());
    lastRegistered = name;
    return name;
  },
  getRegistered: () => registry,
  // The screen registered most recently — what a just-loaded file registered,
  // even when other screens are already in the registry.
  getLast: () => (lastRegistered ? [lastRegistered, registry.get(lastRegistered)] : null),
  clearLast: () => (lastRegistered = null),
};

export const Platform = {
  OS: "surface",
  select: (spec) => spec.surface ?? spec.native ?? spec.default,
};

export const Dimensions = {
  get: () => ({ width: 390, height: 844, scale: 3, fontScale: 1 }),
  addEventListener: () => ({ remove() {} }),
};

// Anything else an app imports: record it, and hand back a host tag of the same
// name. Surface renders an unknown tag as a labelled Stub, so a missing
// component shows up on screen and in the ledger instead of crashing.
const defined = {
  View, Text, Image, ScrollView, TextInput, Pressable, TouchableOpacity,
  TouchableHighlight, TouchableWithoutFeedback, Switch, SafeAreaView,
  KeyboardAvoidingView, Button, FlatList, StyleSheet, AppRegistry, Platform,
  Dimensions, missing, default: undefined,
};

export default new Proxy(defined, {
  get(target, prop) {
    if (prop in target) return target[prop];
    if (typeof prop !== "string") return undefined;
    missing.add(prop);
    return prop; // unknown component → host tag → Surface Stub
  },
});
