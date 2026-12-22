// One way to ask any model: `ask({ system, prompt, image, schema, signal })`
// gives `{ value, usage }`, where `value` follows the schema. `image` is
// `{ png, width, height }`. `points(image)` says which numbers the model should
// use for a place on the picture, and `place` turns them back into the phone's.
import { spawn } from "node:child_process";
import { Failure, postJson } from "./http.mjs";

export const DEFAULT_CLAUDE = "claude-opus-5-5";

function parse(text, who) {
  try {
    return JSON.parse(text);
  } catch {
    throw new Failure(`${who} gave no usable answer`);
  }
}

const base = (url) => url.replace(/\/+$/, "");
const data = (image) => image.png.toString("base64");

// Claude shrinks a picture over its limits and then counts pixels on the small
// one. This is the size it ends up with, as documented for these models.
export function shrunk(width, height, maxEdge, maxTokens) {
  const cells = (n) => Math.ceil(n / 28);
  const fits = (w, h) => cells(w) * 28 <= maxEdge && cells(h) * 28 <= maxEdge && cells(w) * cells(h) <= maxTokens;
  if (fits(width, height)) return [width, height];
  if (height > width) return shrunk(height, width, maxEdge, maxTokens).reverse();
  // Halves go to the even neighbour there.
  const round = (n) => (n % 1 === 0.5 ? 2 * Math.round(n / 2) : Math.round(n));
  let low = 1;
  let high = width;
  while (low + 1 < high) {
    const middle = (low + high) >> 1;
    if (fits(middle, Math.max(round((middle * height) / width), 1))) low = middle;
    else high = middle;
  }
  return [low, Math.max(round((low * height) / width), 1)];
}

const makers = {
  ollama({ url = "http://127.0.0.1:11434", model }) {
    return async ({ system, prompt, image, schema, signal }) => {
      const reply = await postJson(base(url) + "/api/chat", {
        who: "Ollama",
        signal,
        body: {
          model,
          messages: [
            { role: "system", content: system },
            { role: "user", content: prompt, ...(image && { images: [data(image)] }) },
          ],
          format: schema,
          stream: false,
          think: false,
          options: { temperature: 0, num_ctx: 8192, num_predict: 1000 },
        },
      });
      if (reply.done_reason === "length") throw new Failure("Ollama ran out of room for its answer");
      return {
        value: parse(reply.message?.content, "Ollama"),
        usage: { input: reply.prompt_eval_count ?? 0, output: reply.eval_count ?? 0 },
      };
    };
  },

  // llama-server, vLLM and the hosted services that speak the same language.
  openai({ url, model, key }) {
    return async ({ system, prompt, image, schema, signal }) => {
      const reply = await postJson(base(url) + "/chat/completions", {
        who: "The model",
        signal,
        headers: key ? { Authorization: "Bearer " + key } : {},
        body: {
          model,
          messages: [
            { role: "system", content: system },
            {
              role: "user",
              content: [
                ...(image ? [{ type: "image_url", image_url: { url: "data:image/png;base64," + data(image) } }] : []),
                { type: "text", text: prompt },
              ],
            },
          ],
          response_format: { type: "json_schema", json_schema: { name: "answer", strict: true, schema } },
        },
      });
      const choice = reply.choices?.[0];
      if (choice?.message?.refusal) throw new Failure("The model declined this task", true, "The model declined this task.");
      if (choice?.finish_reason === "length") throw new Failure("The model ran out of room for its answer");
      return {
        value: parse(choice?.message?.content, "The model"),
        usage: { input: reply.usage?.prompt_tokens ?? 0, output: reply.usage?.completion_tokens ?? 0 },
      };
    };
  },

  anthropic({ url = "https://api.anthropic.com", model = DEFAULT_CLAUDE, key, token, effort = "medium" }) {
    // When these decline, the service can try another model in the same call.
    const fallback = /^claude-(fable-5-[12]|opus-5(-5)?|sonnet-5-5)$/.test(model);
    return async ({ system, prompt, image, schema, signal }) => {
      const reply = await postJson(base(url) + "/v1/messages", {
        who: "Claude",
        signal,
        // Long enough for a model that thinks before it answers.
        timeout: 600_000,
        headers: {
          "anthropic-version": "2026-10-21",
          ...(key ? { "x-api-key": key } : { Authorization: "Bearer " + token }),
          ...(fallback && { "anthropic-beta": "server-side-fallback-2026-07-01" }),
        },
        body: {
          model,
          max_tokens: 16000,
          system,
          ...(fallback && { fallbacks: "default" }),
          output_config: { ...(effort && { effort }), format: { type: "json_schema", schema } },
          messages: [
            {
              role: "user",
              content: [
                ...(image
                  ? [{ type: "image", source: { type: "base64", media_type: "image/png", data: data(image) } }]
                  : []),
                { type: "text", text: prompt },
              ],
            },
          ],
        },
      });
      if (reply.stop_reason === "refusal") throw new Failure("Claude declined this task", true, "The model declined this task.");
      if (reply.stop_reason === "max_tokens") throw new Failure("Claude ran out of room for its answer");
      const text = (reply.content ?? []).filter((part) => part.type === "text").map((part) => part.text);
      return {
        value: parse(text.join(""), "Claude"),
        usage: { input: reply.usage?.input_tokens ?? 0, output: reply.usage?.output_tokens ?? 0 },
      };
    };
  },
};

// Claude through the Claude Code program and its owner's sign-in, so a Claude
// subscription pays. It gets text only: no tools, no settings, no memory. The
// answer streams in, and `early(value)` is called once with the first fields
// up to `upTo` as soon as they are complete, before the rest has arrived.
function claudeCode({ program = "claude", model = DEFAULT_CLAUDE, effort = "medium" }) {
  return ({ system, prompt, image, schema, signal, early, upTo }) =>
    new Promise((resolve, reject) => {
      if (image) return reject(new Failure("Claude Code is given text only here", true));
      const args = ["-p", "--model", model, "--effort", effort, "--output-format", "stream-json", "--verbose", "--include-partial-messages",
        "--json-schema", JSON.stringify(schema), "--system-prompt", system, "--tools", "", "--strict-mcp-config", "--setting-sources", "", "--no-session-persistence"];
      // A key in the environment would make it bill the key, not the subscription.
      const env = { ...process.env };
      delete env.ANTHROPIC_API_KEY;
      delete env.ANTHROPIC_AUTH_TOKEN;
      const child = spawn(program, args, { env, signal, stdio: ["pipe", "pipe", "pipe"], timeout: 600_000 });
      let pending = "";
      let written = "";
      let reply = null;
      let err = "";
      // The first fields end at this key's value, outside any string.
      const end = upTo && new RegExp(`(?<!\\\\)"${upTo}"\\s*:\\s*(true|false|-?\\d+|"(?:[^"\\\\]|\\\\.)*")`, "g");
      const line = (text) => {
        let event;
        try {
          event = JSON.parse(text);
        } catch {
          return;
        }
        if (event?.type === "result") reply = event;
        const part = event?.event?.delta?.partial_json ?? event?.event?.delta?.text;
        if (!part || !early || !end) return;
        written += part;
        // The key can also stand inside a string that is still being written.
        for (const found of written.matchAll(end)) {
          let first;
          try {
            first = JSON.parse(written.slice(0, found.index + found[0].length) + "}");
          } catch {
            continue;
          }
          const call = early;
          early = null;
          return call(first);
        }
      };
      // An error that is thrown in a listener would end the whole service.
      const safely = (listener) => (value) => {
        try {
          listener(value);
        } catch (error) {
          reject(error);
        }
      };
      child.stdout.on("data", safely((chunk) => {
        pending += chunk;
        let at;
        while ((at = pending.indexOf("\n")) >= 0) {
          line(pending.slice(0, at));
          pending = pending.slice(at + 1);
        }
      }));
      child.stderr.on("data", (chunk) => (err += chunk));
      child.on("error", (error) =>
        reject(error.name === "AbortError" ? error : new Failure(`Claude Code did not start: ${error.code ?? error.message}`, error.code === "ENOENT")));
      child.on("close", safely((code) => {
        if (signal?.aborted) return;
        if (pending) line(pending);
        if (!reply) return reject(new Failure(`Claude Code stopped (${code}): ${err.trim().slice(0, 300)}`));
        if (reply.is_error) {
          const text = String(reply.result ?? reply.subtype ?? "");
          return reject(new Failure(`Claude Code: ${text.slice(0, 300)}`, /log ?in|auth|sign/i.test(text)));
        }
        const value = reply.structured_output ?? parse(String(reply.result ?? ""), "Claude");
        const usage = reply.usage ?? {};
        resolve({
          value,
          usage: {
            input: (usage.input_tokens ?? 0) + (usage.cache_read_input_tokens ?? 0) + (usage.cache_creation_input_tokens ?? 0),
            output: usage.output_tokens ?? 0,
          },
        });
      }));
      // It can leave before it has read the question. "close" says why.
      child.stdin.on("error", () => {});
      child.stdin.end(prompt);
    });
}
makers["claude-code"] = claudeCode;

// `settings` is `{ kind, model, url, keyEnv, vision, points, effort }`. A key is
// named by its environment variable, so it is never written to the database.
export function checkModel(settings) {
  const { kind, model, url, keyEnv, vision, points, effort, program } = settings ?? {};
  if (!Object.hasOwn(makers, kind ?? "")) throw Error("The model's kind is ollama, openai, anthropic or claude-code.");
  if (vision && kind === "claude-code") throw Error("claude-code is given text only; use eyes to see.");
  if (!model && !/^(anthropic|claude-code)$/.test(kind)) throw Error(`Name the model for ${kind}.`);
  if (kind === "openai" && !url) throw Error("An openai model needs its url, such as http://127.0.0.1:8080/v1.");
  if (url && !/^https?:$/.test(new URL(url).protocol)) throw Error("The model's url starts with http or https.");
  if (points !== undefined && points !== 1000 && points !== "pixels") throw Error('points is "pixels" or 1000.');
  return { kind, model, url, keyEnv, vision, points, effort, program };
}

// With `eyes`, another model looks at the pictures and this one gets only what
// they tell, unless its own settings say that it sees.
export function makeModel(settings, { env = process.env, eyes = false } = {}) {
  const checked = checkModel(settings);
  const { kind, keyEnv } = checked;
  const key = keyEnv ? env[keyEnv] : kind === "anthropic" ? env.ANTHROPIC_API_KEY : undefined;
  const token = kind === "anthropic" && !key && !keyEnv ? env.ANTHROPIC_AUTH_TOKEN : undefined;
  if (keyEnv && !key) throw new Failure(`${keyEnv} is not set`, true);
  if (kind === "anthropic" && !key && !token) throw new Failure("Set ANTHROPIC_API_KEY, or name another variable in keyEnv", true);
  const name = checked.model ?? DEFAULT_CLAUDE;
  const older = /^claude-(opus|sonnet)-4-[0-6]\b|^claude-haiku-4/.test(name);
  const points = ({ width, height }) => {
    if (checked.points === 1000) return [1000, 1000];
    if (kind !== "anthropic") return [width, height];
    return older ? shrunk(width, height, 1568, 1568) : shrunk(width, height, 2576, 4784);
  };
  return {
    vision: kind === "claude-code" ? false : checked.vision ?? !eyes,
    ask: makers[kind]({ ...checked, model: name, key, token }),
    points,
    place(image, x, y) {
      const [w, h] = points(image);
      const on = (n, size, full) => Math.round((Math.min(Math.max(n, 0), size) * (full - 1)) / size);
      return [on(x, w, image.width), on(y, h, image.height)];
    },
  };
}
