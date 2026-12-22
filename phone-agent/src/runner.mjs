// Gives queued tasks to phones and takes them step by step. All it knows is in
// the store: stop the program at any point and the next one goes on from there.
import { setTimeout as sleep } from "node:timers/promises";
import { step as takeStep, waysOf } from "./loop.mjs";
import { apart } from "./http.mjs";
import { makeModel } from "./models.mjs";


export function makeRunner({
  store, surface, ocr = null, eyes = null, fast = null, defaultModel, parallel = 4, holdMs = 15 * 60_000, tickMs = 1000,
  retryMs = 1000, modelFor, clock = Date.now, log = console.error,
}) {
  // Surface lets a claim last an hour at most.
  if (!(holdMs > 0 && holdMs <= 55 * 60_000)) throw Error("A phone is held for a person for up to 55 minutes.");
  // Longer than the slowest answer of a model, and than the wait for a person.
  const claimSeconds = Math.max(900, Math.ceil(holdMs / 1000) + 60);
  const working = new Map();
  // The kind of each phone: its model and version of Android.
  const devices = new Map();
  let closing = false;
  let ticking = null;
  let timer = null;

  const make = modelFor ?? ((customer) => makeModel(store.modelOf(customer) ?? defaultModel, { eyes: Boolean(eyes) }));
  // A plain command needs no model, so one that cannot be used, as when its key
  // is missing, is a problem only for a step that asks it.
  const model = (customer) => {
    try {
      return make(customer);
    } catch (error) {
      return { vision: false, ask: async () => { throw error; } };
    }
  };
  const agentOf = (id) => "task " + id.slice(0, 8);
  // The claim runs out by itself when Surface cannot be told.
  const free = (task) => surface.release(task.serial, agentOf(task.id)).catch(() => {});

  // Stop, unless the owner has stopped it first. The phone is kept for a while
  // when a person has to do something on this very screen. A program that
  // failed is not on the screen, so its phone goes back at once.
  async function settle(task, status, { reason, result, keep = status === "needs_person" } = {}) {
    const moved = store.move(task.id, ["running"], status, { reason, result, hold: keep ? clock() + holdMs : 0 });
    if (!moved || !keep) await free(task);
  }

  async function work(id, signal) {
    let failures = 0;
    while (!closing) {
      const task = store.get(id);
      if (task.status !== "running") {
        if (task.status !== "waiting") await free(task);
        return;
      }
      if (task.steps >= task.max_steps) return settle(task, "failed", { reason: `not done after ${task.steps} steps` });
      if (task.spent_ms >= task.max_ms) return settle(task, "failed", { reason: `not done after ${Math.round(task.max_ms / 60_000)} minutes of work` });

      const from = performance.now();
      const spent = () => performance.now() - from;
      const approved = store.approved(id);
      let event = null;
      let state = JSON.parse(task.state);
      try {
        const agent = agentOf(id);
        const phone = await surface.claim(task.serial, agent, claimSeconds, signal);
        if (phone.locked) return await settle(task, "needs_person", { reason: "The phone is locked. Unlock it, then resume the task." });
        const out = await takeStep({
          task, past: store.past(id), state, approved, surface, ocr, eyes, fast,
          model: model(task.customer), serial: task.serial, agent, signal,
          notesFor: (app) => store.notesFor(task.customer, app, devices.get(task.serial) ?? null),
          begin(text, reached) {
            // The last look at what the owner wants before the phone is touched.
            if (closing || store.get(id).status !== "running") return false;
            if (approved && !store.useUp(approved.id)) return false;
            // Saved first, so that a crash cannot make a planned move twice.
            state = reached;
            store.spend(id, { state, usage: { input: 0, output: 0 }, ms: 0, steps: 0 });
            event = store.say(id, "step", text);
            return true;
          },
        });
        failures = 0;
        store.spend(id, { state: out.state, usage: out.usage, ms: spent(), steps: out.text ? 1 : 0 });
        if (event !== null) store.outcome(event, out.outcome);
        else if (out.text) {
          if (approved) store.useUp(approved.id);
          store.say(id, "step", out.text, out.outcome);
        }
        if (out.proposal) store.propose(id, out.proposal, out.picture, clock() + holdMs);
        else if (out.status) {
          // A plain command, which asked no model, has nothing to teach one.
          const { calls, route } = out.state;
          if (out.status === "done" && calls.fast + calls.strong && devices.has(task.serial)) store.learn(task.customer, devices.get(task.serial), task.goal, waysOf(route));
          return await settle(task, out.status, out);
        }
      } catch (error) {
        if (signal.aborted) continue;
        failures += 1;
        store.spend(id, { state, usage: { input: 0, output: 0 }, ms: spent(), steps: 0 });
        const shown = error.shown ?? "The program failed at this step.";
        if (event !== null) store.outcome(event, "unknown, the phone did not answer");
        else store.say(id, "problem", shown);
        log(`task ${id}:`, error.fatal === undefined ? error : error.message);
        if (error.fatal !== false || failures >= 6) return settle(task, "needs_person", { reason: shown, keep: false });
        await sleep(Math.min(retryMs * 2 ** failures, 60_000) * apart(), undefined, { signal }).catch(() => {});
      }
    }
  }

  async function tick() {
    for (const task of store.holding())
      if (task.hold_until <= clock()) {
        if (task.status === "waiting") store.ask(task.customer, task.id, "pause");
        else store.letGo(task.id);
        await free(task);
      }
    const queued = store.queued();
    if (!queued.length || working.size >= parallel) return;
    let phones;
    try {
      const found = await surface.phones();
      for (const { id, model, android } of found) devices.set(id, `${model} ${android}`);
      phones = new Set(found.filter((phone) => phone.answering).map((phone) => phone.id));
    } catch (error) {
      log("phones:", error.message);
      for (const task of queued) store.stuck(task.id, "the phones cannot be reached now");
      return;
    }
    // All at once: a hundred phones that are claimed one by one start late.
    const held = store.held();
    const taking = [];
    for (const task of queued) {
      if (working.size + taking.length >= parallel) break;
      if (working.has(task.id)) continue;
      const eligible = store.eligible(task);
      const fits = eligible.filter((serial) => phones.has(serial));
      const why = fits.length ? "waiting for a phone to be free" : eligible.length ? "waiting for a phone that is on"
        : store.phonesOf(task.customer).length ? "waiting for a matching phone" : "you have no phone yet";
      if (fits.some((serial) => !held.has(serial))) taking.push(take(task, fits, held, why));
      else store.stuck(task.id, why);
    }
    await Promise.all(taking);
  }

  // Up to its first claim this runs by itself, so no two tasks take one phone.
  async function take(task, fits, held, why) {
    for (const serial of fits) {
      if (held.has(serial)) continue;
      held.add(serial);
      try {
        await surface.claim(serial, agentOf(task.id), claimSeconds);
      } catch {
        continue;   // Somebody else works on it.
      }
      if (closing || !store.start(task.id, serial)) return free({ ...task, serial });
      const stop = new AbortController();
      const done = work(task.id, stop.signal)
        .catch(async (error) => {
          log(error);
          store.move(task.id, ["running"], "needs_person", { reason: "The program failed at this step." });
          await free({ ...task, serial });
        })
        .finally(() => {
          working.delete(task.id);
          poke();
        });
      working.set(task.id, { stop, done });
      return;
    }
    store.stuck(task.id, why);
  }

  function poke() {
    clearTimeout(timer);
    if (closing) return;
    if (ticking) {
      timer = setTimeout(poke, 20);
      return;
    }
    ticking = tick()
      .catch(log)
      .finally(() => {
        ticking = null;
        if (!closing) timer = setTimeout(poke, tickMs);
      });
  }

  return {
    start() {
      store.recover();
      poke();
    },
    poke,
    // Called after the store was told: ends a wait for the model at once.
    stopTask(id) {
      working.get(id)?.stop.abort();
    },
    async freeTask(task) {
      if (task.serial && !working.has(task.id)) await free(task);
    },
    async close() {
      closing = true;
      clearTimeout(timer);
      for (const { stop } of working.values()) stop.abort();
      await ticking;
      await Promise.all([...working.values()].map(({ done }) => done));
    },
  };
}
