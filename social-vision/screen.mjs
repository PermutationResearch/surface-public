// What the rules need to know about the name of a button. The phone agent has
// the same ones in crates/surface-agent/src/screen.rs.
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
