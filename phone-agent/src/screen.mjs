// What the rules need to know about a screen. The model is not asked about any
// of this: whatever it says, these hold.

const LINE = /^(\d+) (\S+) "(.*)" at (-?\d+),(-?\d+)(.*)$/;

export function readLines(look) {
  return look.screen
    .split("\n")
    .map((text) => LINE.exec(text))
    .filter(Boolean)
    .map(([, n, role, name, x, y, marks]) => ({
      n: Number(n), role, name, x: Number(x), y: Number(y), focused: marks.includes(" focused"),
    }));
}

// Whole labels only. A message that mentions a captcha is not one.
const CHECKS = [
  /^i.?(?:m| am) not a robot$/i,
  /^je ne suis pas un robot$/i,
  /^(?:please )?(?:verify|confirm|prove)(?: that)? (?:you are|you.re|it.s|its) (?:a )?(?:human|you|not a (?:ro)?bot)\b.{0,12}$/i,
  /^(?:re)?captcha\b.{0,20}$/i,
  /^(?:enter|type)(?: the| your)? (?:\d-digit |verification |security |confirmation |login |sms )+code\b.{0,30}$/i,
  /^two-(?:factor|step) (?:authentication|verification)$/i,
  /^(?:unusual|suspicious) (?:login |sign-in )?(?:activity|attempt|traffic)(?: detected)?$/i,
  /^your account (?:has been|is|was) (?:temporarily )?(?:suspended|locked|restricted|disabled)\b.{0,30}$/i,
];

// Why this screen is for a person, or null. A task never gets past a check that
// is there to keep programs out, and never signs in.
export function forPerson(labels, layers) {
  if (layers.some((layer) => layer.password)) return "The app asks for a password.";
  const check = labels.map((label) => label.trim()).find((label) => CHECKS.some((is) => is.test(label)));
  return check ? `The app checks who is there: ${JSON.stringify(check.slice(0, 80))}.` : null;
}

const WEIGHTY = new Set(
  (
    "send post publish share tweet repost retweet reply comment follow unfollow like subscribe unsubscribe join invite " +
    "buy pay purchase order checkout donate tip transfer withdraw deposit book reserve bid " +
    "delete remove erase reset uninstall deactivate block report " +
    "confirm submit accept agree allow authorize authorise approve install call dial " +
    "envoyer publier partager commenter suivre aimer abonner payer acheter commander réserver virer " +
    "répondre désabonner aimer aime inscrire " +
    "supprimer effacer bloquer signaler confirmer soumettre accepter autoriser installer appeler"
  ).split(" "),
);

const PHRASES = new Set(["check out", "sign up"]);
const LEAD = new Set("yes ok okay oui please tap double click press to and continue".split(" "));

// A button whose name says it does something that cannot be taken back, or that
// others will see. A long name is mostly a row of a list, which can mention
// anything, so it counts only when it starts with such a word.
export function isWeighty(name) {
  const words = name.normalize("NFC").toLowerCase().match(/\p{L}+/gu) ?? [];
  const says = (i) => WEIGHTY.has(words[i]) || PHRASES.has(`${words[i]} ${words[i + 1]}`);
  return words.length <= 5 ? words.some((_, i) => says(i)) : says(words.findIndex((word) => !LEAD.has(word)));
}

const VAGUE = /^(?:ok|okay|yes|oui|continue|continuer|proceed|next|suivant|done|terminer|finish|daccord)?$/i;

// A button that says nothing of what it does, so that somebody has to read the
// screen around it first.
export const isVague = ({ role, name }) => name === role || VAGUE.test(name.replace(/[^\p{L}\p{N}]/gu, ""));

export const isSearch = (name) => /search|find|url|address bar|web address|recherche|chercher/i.test(name);

// Text read off a picture without the phone's own clock, which changes by itself.
export const steady = (texts) => texts.filter((text) => !/^\s*\d{1,2}:\d{2}(?:\s?[ap]\.?m\.?)?\s*$/i.test(text));

// What a touch at a point would land on: the smallest layer there that takes
// touches, else the smallest with a name.
export function hitAt(layers, x, y) {
  const there = layers
    .filter(({ frame: f }) => x >= f.x && y >= f.y && x < f.x + f.w && y < f.y + f.h)
    .sort((a, b) => a.frame.w * a.frame.h - b.frame.w * b.frame.h);
  const hit = there.find((layer) => layer.clickable) ?? there.find((layer) => layer.label);
  return { name: hit?.name ?? "", role: hit?.role ?? "" };
}

// The names of all that a finger passes over on its way.
export function namesAlong(layers, [x, y], [u, v]) {
  const names = new Set();
  for (let i = 0; i <= 20; i++) {
    const [a, b] = [x + ((u - x) * i) / 20, y + ((v - y) * i) / 20];
    for (const { frame: f, name } of layers)
      if (name && a >= f.x && b >= f.y && a < f.x + f.w && b < f.y + f.h) names.add(name);
  }
  return [...names];
}

// From where to where a line goes across the screen, or null.
export function widthOf(layers, line) {
  const same = layers.find(({ role, frame: f }) => role === line.role && Math.abs(f.x + f.w / 2 - line.x) <= 1 && Math.abs(f.y + f.h / 2 - line.y) <= 1);
  return same ? [same.frame.x, same.frame.x + same.frame.w] : null;
}

// What is at a point by the text read off the picture, for a screen that lists
// nothing: the nearest text a finger there would be taken to mean.
export function textAt(read, x, y, { width, height }) {
  const near = read
    .filter((r) => r.x !== undefined && Math.abs(r.x - x) < width * 0.25 && Math.abs(r.y - y) < height * 0.03)
    .sort((a, b) => Math.hypot(a.x - x, a.y - y) - Math.hypot(b.x - x, b.y - y));
  return { name: near[0]?.text ?? "", role: "" };
}
