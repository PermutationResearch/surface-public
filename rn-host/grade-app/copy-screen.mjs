// Copies the screen to grade into this app, so the phone runs the very files
// Surface runs. The bundler only reads files inside the app's own folder.
import { cpSync, rmSync } from "node:fs";
import { fileURLToPath } from "node:url";

const from = fileURLToPath(new URL("../examples/feed", import.meta.url));
const to = fileURLToPath(new URL("feed", import.meta.url));
rmSync(to, { recursive: true, force: true });
cpSync(from, to, { recursive: true });
console.log(`copied ${from} to ${to}`);
