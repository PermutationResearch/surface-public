#!/usr/bin/env node
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { checkModel, makeModel } from "./models.mjs";
import { makeEyes } from "./eyes.mjs";
import { makeReader } from "./ocr.mjs";
import { makeRunner } from "./runner.mjs";
import { makeServer } from "./server.mjs";
import { lockFolder, openStore } from "./store.mjs";
import { connect } from "./surface.mjs";
import { getLanguage, makeVoice } from "./voice.mjs";

const USE = `phone-agent serve
phone-agent customers
phone-agent customer add <name> [model as JSON]
phone-agent phone give <customer> <phone id> [more phone ids]
phone-agent phone take <phone id>
phone-agent account bind <customer> <alias> <phone id>
phone-agent account list <customer>
phone-agent account unbind <customer> <alias>
phone-agent key add <customer> tasks|approve
phone-agent key drop <customer> tasks|approve
phone-agent language get <language, such as fr-CA>

A model is {"kind": "ollama"|"openai"|"anthropic", "model": "...", "url": "...",
"keyEnv": "NAME_OF_VARIABLE", "vision": true, "points": "pixels"|1000, "effort": "medium"}.
See README.md for the settings in the environment.`;

const env = process.env;
const here = (path) => fileURLToPath(new URL("../" + path, import.meta.url));
const folder = env.PHONE_AGENT_DIR || here("var");

function json(name) {
  if (!env[name]) return null;
  try {
    return JSON.parse(env[name]);
  } catch {
    throw Error(`${name} is not JSON.`);
  }
}

function number(name, fallback, low, high) {
  const value = Number(env[name] || fallback);
  if (!Number.isInteger(value) || value < low || value > high) throw Error(`${name} is a whole number from ${low} to ${high}.`);
  return value;
}

function serve() {
  const model = json("PHONE_AGENT_MODEL") ?? { kind: "anthropic" };
  const reader = json("PHONE_AGENT_OCR");
  const sight = json("PHONE_AGENT_EYES");
  const eyes = sight && makeEyes(makeModel(sight));
  const quick = json("PHONE_AGENT_FAST");
  const fast = quick && makeModel(quick, { eyes: Boolean(eyes) });
  const port = number("PHONE_AGENT_PORT", 8792, 1, 65535);
  const parallel = number("PHONE_AGENT_PARALLEL", 4, 1, 100);
  const holdMs = number("PHONE_AGENT_HOLD_MINUTES", 15, 1, 55) * 60_000;
  checkModel(model);
  // Say at once that a key is missing, rather than at the first task.
  try {
    makeModel(model, { eyes: Boolean(eyes) });
  } catch (error) {
    console.error(`${error.message}. Tasks of customers without a model of their own will wait for it.`);
  }
  const surface = connect({
    url: env.SURFACE_URL || "http://127.0.0.1:8787",
    token: env.SURFACE_TOKEN,
    tokenFile: join(env.SURFACE_OPTCHAT_DIR || here("../var/optchat"), "access-token"),
  });
  const unlock = lockFolder(folder);
  const store = openStore(folder);
  const runner = makeRunner({ store, surface, ocr: reader && makeReader(reader), eyes, fast, defaultModel: model, parallel, holdMs });
  const voice = process.platform === "darwin" ? makeVoice(folder, env.PHONE_AGENT_LANGUAGE || "en-US") : null;
  const server = makeServer({ store, runner, surface, voice });
  server.on("error", (error) => {
    console.error(error.message);
    process.exit(1);
  });
  server.listen(port, "127.0.0.1", () => {
    runner.start();
    console.log(`phone-agent listens on http://127.0.0.1:${port}`);
  });
  let leaving = false;
  const leave = async () => {
    if (leaving) return;
    leaving = true;
    server.close();
    server.closeAllConnections();
    await runner.close();
    store.close();
    unlock();
  };
  process.on("SIGINT", leave);
  process.on("SIGTERM", leave);
}

function manage([what, verb, ...rest]) {
  const store = openStore(folder);
  try {
    if (what === "customers") return store.customers().map(({ name, phones }) => `${name}: ${phones ?? "no phones"}`).join("\n") || "No customers yet.";
    if (what === "customer" && verb === "add" && rest.length <= 2) {
      const { name } = store.addCustomer(rest[0], rest[1] ? checkModel(JSON.parse(rest[1])) : null);
      return `${name} is added. Give them a phone and a key.`;
    }
    if (what === "phone" && verb === "give" && rest.length >= 2) {
      const [name, ...serials] = rest;
      const customer = store.customer(name);
      for (const serial of serials) store.givePhone(customer, serial);
      return `${serials.join(", ")} ${serials.length > 1 ? "are" : "is"} ${name}'s.`;
    }
    if (what === "phone" && verb === "take" && rest.length === 1) {
      store.takePhone(rest[0]);
      return `${rest[0]} is nobody's. It still holds the last customer's accounts and files: wipe it before you give it away.`;
    }
    if (what === "account" && verb === "bind" && rest.length === 3) {
      store.bindAccount(store.customer(rest[0]), rest[1], rest[2]);
      return `Bound ${rest[1]} to ${rest[2]} for ${rest[0]}.`;
    }
    if (what === "account" && verb === "list" && rest.length === 1) {
      return store.bindings(store.customer(rest[0]).id).map(({ account, serial }) => `${account}  ${serial}`).join("\n") || "No bindings.";
    }
    if (what === "account" && verb === "unbind" && rest.length === 2) {
      store.unbindAccount(store.customer(rest[0]), rest[1]);
      return `Unbound ${rest[1]} for ${rest[0]}. The device still holds its local data.`;
    }
    if (what === "key" && verb === "add" && rest.length === 2) return `${store.addKey(store.customer(rest[0]), rest[1])}\nThis is shown once.`;
    if (what === "key" && verb === "drop" && rest.length === 2) return `${store.dropKeys(store.customer(rest[0]), rest[1])} dropped.`;
    throw Error(USE);
  } finally {
    store.close();
  }
}

try {
  const [what, verb, language] = process.argv.slice(2);
  if (what === "serve") serve();
  else if (what === "language" && verb === "get" && language) {
    await getLanguage(folder, language);
    console.log(`${language} is ready. Start with PHONE_AGENT_LANGUAGE=${language} to use it.`);
  }
  else console.log(manage(process.argv.slice(2)));
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
