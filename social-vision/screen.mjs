// What the rules need to know about the name of a button. The phone agent has
// the same ones in crates/surface-agent/src/screen.rs.
const WEIGHTY = new Set(
  (
    "send post publish share tweet repost retweet reply comment follow unfollow like subscribe unsubscribe join invite " +
    "buy pay purchase order checkout donate tip transfer withdraw deposit book reserve bid " +
    "forward connect decline leave upgrade " +
    "delete remove erase reset uninstall deactivate block report discard archive wipe logout signout " +
    "confirm submit accept agree allow authorize authorise approve install call dial " +
    "envoyer publier partager commenter suivre aimer abonner payer acheter commander réserver virer " +
    "répondre désabonner aime inscrire " +
    "transférer refuser quitter résilier abandonner archiver vider déconnecter déconnexion " +
    "supprimer effacer bloquer signaler confirmer soumettre accepter autoriser installer appeler"
  ).split(" "),
);

// Words that only say so together: "Clear" alone mostly empties a search field.
const PHRASES = {
  check: "out",
  sign: "up out off",
  log: "out off",
  free: "trial",
  essai: "gratuit",
  empty: "trash bin the",
  clear: "all data history storage chat app browsing everything",
  cancel: "subscription membership plan order booking reservation my your",
  annuler: "l la mon",
};
const phrases = new Set(Object.entries(PHRASES).flatMap(([first, then]) => then.split(" ").map((next) => `${first} ${next}`)));
const LEAD = new Set("yes ok okay oui please tap double click press to and continue i want".split(" "));

const wordsOf = (name) => name.normalize("NFC").toLowerCase().match(/\p{L}+/gu) ?? [];

// A button whose name says it does something that cannot be taken back, or that
// others will see. A long name is mostly a row of a list, which can mention
// anything, so it counts only when it starts with such a word.
export function isWeighty(name) {
  const words = wordsOf(name);
  const says = (i) => WEIGHTY.has(words[i]) || phrases.has(`${words[i]} ${words[i + 1]}`);
  return words.length <= 5 ? words.some((_, i) => says(i)) : says(words.findIndex((word) => !LEAD.has(word)));
}

const VAGUE = /^(?:ok|okay|yes|oui|continue|continuer|proceed|next|suivant|done|terminer|finish|daccord)?$/i;

// A button that says nothing of what it does, so that somebody has to read the
// screen around it first.
export const isVague = ({ role, name }) => name === role || VAGUE.test(name.replace(/[^\p{L}\p{N}]/gu, ""));

const WRITES = new Set(
  (
    "message messages msg comment reply write say tell post caption tweet chat note " +
    "send email mail text review feedback répondre réponse écrire écrivez commentaire commenter envoyer"
  ).split(" "),
);

// A field where Enter only looks something up. A field to write in can have such
// a word in it too, from the name of a person or a group: "Message Findlay".
export function isSearch(name) {
  const words = wordsOf(name);
  const searches = (word) => /^(?:search|url)|^(?:find|recherche|rechercher|chercher)$/.test(word);
  const address = /\b(?:address bar|web address)\b/.test(words.join(" "));
  return (words.length > 0 && searches(words[0])) || ((address || words.some(searches)) && !words.some((word) => WRITES.has(word)));
}

// Text read off a picture without the phone's own clock, which changes by itself.
export const steady = (texts) => texts.filter((text) => !/^\s*\d{1,2}:\d{2}(?:\s?[ap]\.?m\.?)?\s*$/i.test(text));
