// Run React Native source straight from disk. Files reached from a screen are
// transformed in memory as Node imports them, so a screen can import its own
// local files and nothing is written anywhere.
import { existsSync, readFileSync, statSync } from "node:fs";
import { registerHooks } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import { transform } from "sucrase";
import { sizeOfPictureFile } from "./picture.mjs";
import { System, withSystem } from "./system.mjs";

// Marks a screen's modules. The number makes every load a fresh copy.
const TAG = "surface-screen";
// Packages that need a phone, and what stands in for them.
const SHIMS = new Map([
  ["react-native", new URL("../shim/react-native/screen.mjs", import.meta.url).href],
  ["react-native-ble-plx", new URL("../shim/react-native-ble-plx/index.mjs", import.meta.url).href],
]);
const SUFFIXES = ["", ".jsx", ".js", ".mjs", "/index.jsx", "/index.js", "/index.mjs"];

const PICTURE = /\.(png|jpe?g)$/i;
const REQUIRED_PICTURE = /\brequire\(\s*(["'])(\.{1,2}\/[^"']+\.(?:png|jpe?g))\1\s*\)/gi;

// Metro lets a screen `require("./photo.png")`. ES modules have no `require`,
// so each such call becomes an import of the same file. The imports go on the
// first line, which keeps every later line number as it was.
function importRequiredPictures(source) {
  const imports = [];
  const body = source.replace(REQUIRED_PICTURE, (_call, _quote, path) => {
    imports.push(`import __picture${imports.length} from ${JSON.stringify(path)};`);
    return `__picture${imports.length - 1}`;
  });
  return imports.join("") + body;
}

// An import of a name `react-native` lacks here would stop the whole screen.
// Taken from the default export instead, it becomes a labelled stub and is
// listed as missing. Line breaks stay, which keeps the line numbers.
const NAMED = /\bimport\s*\{([^}]*)\}\s*from\s*(["'])react-native\2/g;
function takeNamesFromDefault(source) {
  let count = 0;
  return source.replace(NAMED, (_all, names) => {
    const from = `__reactNative${count++}`;
    return `import ${from} from "react-native"; const {${names.replace(/\sas\s/g, ": ")}} = ${from}`;
  });
}

const loadOf = (url) => (url?.startsWith("file:") ? new URL(url).searchParams.get(TAG) : null);

// React Native imports leave out the extension and may name a directory.
function findFile(url) {
  const path = fileURLToPath(url);
  const hit = SUFFIXES.map((suffix) => path + suffix).find(
    (file) => existsSync(file) && statSync(file).isFile(),
  );
  if (!hit) throw new Error("Cannot find " + path);
  return pathToFileURL(hit);
}

registerHooks({
  resolve(specifier, context, next) {
    const load = loadOf(context.parentURL);
    if (!load) return next(specifier, context);
    const shim = SHIMS.get(specifier);
    if (shim) return { url: withSystem(shim, load), format: "module", shortCircuit: true };
    if (/^\.{0,2}\//.test(specifier)) {
      const file = findFile(new URL(specifier, context.parentURL));
      file.search = `?${TAG}=${load}`;
      return { url: file.href, format: "module", shortCircuit: true };
    }
    // The screen must share the host's React; hooks break across two copies.
    const react = specifier === "react" || specifier.startsWith("react/");
    return next(specifier, react ? { ...context, parentURL: import.meta.url } : context);
  },
  load(url, context, next) {
    if (!loadOf(url)) return next(url, context);
    const filePath = fileURLToPath(url);
    if (PICTURE.test(filePath)) {
      // A picture is its path, which Surface reads and decodes itself, and
      // its own size, which is the size it has on a phone until a style says
      // otherwise.
      const picture = { uri: filePath, ...sizeOfPictureFile(filePath) };
      const source = `export default ${JSON.stringify(picture)};`;
      return { format: "module", source, shortCircuit: true };
    }
    const { code } = transform(takeNamesFromDefault(importRequiredPictures(readFileSync(filePath, "utf8"))), {
      transforms: ["jsx"],
      jsxRuntime: "automatic",
      filePath,
    });
    return { format: "module", source: code, shortCircuit: true };
  },
});

let loads = 0;

// Run a screen's file on a simulated phone of its own, and return that phone.
export async function importScreen(path, os) {
  const load = String(++loads);
  const system = new System(os, load);
  const url = pathToFileURL(path);
  url.search = `?${TAG}=${load}`;
  try {
    await import(url.href);
  } catch (error) {
    system.close();
    throw error;
  }
  return system;
}
