// One JSON request, tried again when trying again can help.
import { setTimeout as sleep } from "node:timers/promises";

// `message` is for the operator's log. `shown` is what a customer may read.
// `fatal` marks what the same request will never get past: a wrong key, a
// refused prompt. A person has to change something first.
export class Failure extends Error {
  constructor(message, fatal = false, shown = "A part of this service does not work now. The operator has the details.") {
    super(message);
    this.fatal = fatal;
    this.shown = shown;
  }
}

// Many phones that failed together must not all try again together.
export const apart = () => 0.75 + Math.random() / 2;

const again = (status) => status === 408 || status === 409 || status === 429 || status >= 500;

export async function postJson(url, { headers = {}, body, signal, timeout = 180_000, tries = 3, who }) {
  for (let turn = 1; ; turn++) {
    let reply;
    let text;
    try {
      reply = await fetch(url, {
        method: "POST",
        headers: { "Content-Type": "application/json", ...headers },
        // A redirect could carry the key and the screen somewhere else.
        redirect: "error",
        signal: AbortSignal.any([AbortSignal.timeout(timeout), ...(signal ? [signal] : [])]),
        body: JSON.stringify(body),
      });
      text = await reply.text();
    } catch (error) {
      signal?.throwIfAborted();
      if (turn >= tries) throw new Failure(`${who} did not answer: ${error.cause?.code ?? error.name}`);
      await sleep(500 * 2 ** turn * apart(), undefined, { signal });
      continue;
    }
    if (reply.ok) {
      try {
        return JSON.parse(text);
      } catch {
        throw new Failure(`${who} gave an answer that is not JSON`);
      }
    }
    if (!again(reply.status) || turn >= tries)
      throw new Failure(`${who} answered ${reply.status}: ${text.slice(0, 300)}`, !again(reply.status));
    const wait = Number(reply.headers.get("retry-after")) * 1000 || 500 * 2 ** turn;
    // Never sooner than the service asked for.
    await sleep(Math.min(wait, 30_000) * (apart() + 0.25), undefined, { signal });
  }
}
