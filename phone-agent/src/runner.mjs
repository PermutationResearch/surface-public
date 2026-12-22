// Gives queued tasks to phones and takes them step by step. All it knows is in
// the store: stop the program at any point and the next one goes on from there.
import { setTimeout as sleep } from "node:timers/promises";
import { step as takeStep } from "./loop.mjs";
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
  let closing = false;
  let ticking = null;
  let timer = null;

  const model = modelFor ?? ((customer) => makeModel(store.modelOf(customer) ?? defaultModel, { eyes: Boolean(eyes) }));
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
        await surface.claim(task.serial, agent, claimSeconds, signal);
        const out = await takeStep({
          task, past: store.past(id), state, approved, surface, ocr, eyes, fast,
          model: model(task.customer), serial: task.serial, agent, signal,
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
        else if (out.status) return await settle(task, out.status, out);
      } catch (error) {
        if (signal.aborted) continue;
        failures += 1;
        store.spend(id, { state, usage: { input: 0, output: 0 }, ms: spent(), steps: 0 });
        const shown = error.shown ?? "The program failed at this step.";
        if (event !== null) store.outcome(event, "unknown, the phone did not answer");
        else store.say(id, "problem", shown);
        log(`task ${id}:`, error.fatal === undefined ? error : error.message);
        if (error.fatal !== false || failures >= 6) return settle(task, "needs_person", { reason: shown, keep: false });
        await sleep(Math.min(retryMs * 2 ** failures, 60_000), undefined, { signal }).catch(() => {});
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
      phones = new Set((await surface.phones()).filter((phone) => phone.answering).map((phone) => phone.id));
    } catch (error) {
      log("phones:", error.message);
      for (const task of queued) store.stuck(task.id, "the phones cannot be reached now");
      return;
    }
    const held = store.held();
    for (const task of queued) {
      if (closing || working.size >= parallel) return;
      if (working.has(task.id)) continue;
      const eligible = store.eligible(task);
      const fits = eligible.filter((serial) => phones.has(serial));
      const why = fits.length ? "waiting for a phone to be free" : eligible.length ? "waiting for a phone that is on"
        : store.phonesOf(task.customer).length ? "waiting for a matching phone" : "you have no phone yet";
      let serial = null;
      for (const one of fits.filter((one) => !held.has(one)))
        try {
          await surface.claim(one, agentOf(task.id), claimSeconds);
          serial = one;
          break;
        } catch {
          // Somebody else works on it.
        }
      if (!serial) {
        store.stuck(task.id, why);
        continue;
      }
      if (!store.start(task.id, serial)) {
        await free({ ...task, serial });
        continue;
      }
      held.add(serial);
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
    }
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
