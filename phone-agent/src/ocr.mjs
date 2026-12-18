// Reads the text on a picture with a small model of its own, for screens that
// list nothing and for models that cannot see. Gives `[{ text, x, y }]`, where
// x and y are the middle of the text on the picture, if the reader tells.
import { postJson } from "./http.mjs";

const PROMPTS = {
  // PaddleOCR-VL says where each text is.
  paddle: "Spotting:",
  // Others, such as VisionPsy2, only say what is there.
  lines: "Read all the text in this screenshot, one line of text per line.",
};
const PLACE = /<\|LOC_(\d+)\|>/g;

// `Ana Ruiz<|LOC_204|><|LOC_189|>…`: four corners, in thousandths.
export function readSpots(answer, { width, height }) {
  return answer
    .replace(/<\/s>\s*$/, "")
    .split("\n")
    .map((line) => {
      const text = line.replace(PLACE, "").trim();
      const at = [...line.matchAll(PLACE)].map((found) => Number(found[1]));
      if (at.length !== 8) return { text };
      const middle = (from, size) => Math.round(((Math.min(at[from], at[from + 2], at[from + 4], at[from + 6]) + Math.max(at[from], at[from + 2], at[from + 4], at[from + 6])) / 2000) * size);
      return { text, x: middle(0, width), y: middle(1, height) };
    })
    .filter(({ text }) => text)
    .slice(0, 200);
}

export function makeReader({ kind = "paddle", url = "http://127.0.0.1:8795/v1", model = "ocr" } = {}) {
  if (!Object.hasOwn(PROMPTS, kind)) throw Error("The reader's kind is paddle or lines.");
  return async (picture, signal) => {
    const reply = await postJson(url.replace(/\/+$/, "") + "/chat/completions", {
      who: "The text reader",
      signal,
      body: {
        model,
        temperature: 0,
        max_tokens: 4000,
        messages: [
          {
            role: "user",
            content: [
              { type: "image_url", image_url: { url: "data:image/png;base64," + picture.png.toString("base64") } },
              { type: "text", text: PROMPTS[kind] },
            ],
          },
        ],
      },
    });
    return readSpots(reply.choices?.[0]?.message?.content ?? "", picture);
  };
}
