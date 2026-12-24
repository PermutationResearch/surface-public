//! What the rules need to know about a screen. The model is not asked about any
//! of this: whatever it says, these hold.
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{cmp::Ordering, iter, sync::LazyLock};
use unicode_normalization::UnicodeNormalization;

/// A pattern that is written here, so it is known to be right.
pub(crate) fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("the patterns of this program are valid")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub n: i64,
    pub role: String,
    pub name: String,
    pub x: i64,
    pub y: i64,
    pub focused: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Frame {
    fn holds(&self, x: f64, y: f64) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Layer {
    /// The place in the list of the box around it.
    pub parent: Option<usize>,
    pub role: String,
    pub name: String,
    pub label: Value,
    pub clickable: bool,
    pub password: bool,
    pub frame: Frame,
}

/// What a touch lands on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Target {
    pub name: String,
    pub role: String,
}

/// A text read off a picture, with its middle when the reader tells it.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub text: String,
    pub at: Option<(i64, i64)>,
}

pub fn read_lines(screen: &str) -> Vec<Line> {
    static LINE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r#"^([0-9]+) (\S+) "(.*)" at (-?[0-9]+),(-?[0-9]+)(.*)$"#));
    let line = |text: &str| {
        let found = LINE.captures(text)?;
        Some(Line {
            n: found[1].parse().ok()?,
            role: found[2].into(),
            name: found[3].into(),
            x: found[4].parse().ok()?,
            y: found[5].parse().ok()?,
            focused: found[6].contains(" focused"),
        })
    };
    screen.split('\n').filter_map(line).collect()
}

/// Whole labels only. A message that mentions a captcha is not one.
static CHECKS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"^i.?(?:m| am) not a robot$",
        r"^je ne suis pas un robot$",
        r"^(?:please )?(?:verify|confirm|prove)(?: that)? (?:you are|you.re|it.s|its) (?:a )?(?:human|you|not a (?:ro)?bot)\b.{0,12}$",
        r"^(?:re)?captcha\b.{0,20}$",
        r"^(?:enter|type)(?: the| your)? (?:[0-9]-digit |verification |security |confirmation |login |sms )+code\b.{0,30}$",
        r"^two-(?:factor|step) (?:authentication|verification)$",
        r"^(?:unusual|suspicious) (?:login |sign-in )?(?:activity|attempt|traffic)(?: detected)?$",
        r"^your account (?:has been|is|was) (?:temporarily )?(?:suspended|locked|restricted|disabled)\b.{0,30}$",
    ]
    .iter()
    .map(|check| pattern(&format!("(?i){check}")))
    .collect()
});

pub fn quoted(text: &str) -> String {
    Value::from(text).to_string()
}

pub fn cut(text: &str, most: usize) -> &str {
    text.char_indices()
        .nth(most)
        .map_or(text, |(at, _)| &text[..at])
}

/// A name for people to read among others.
pub fn called(name: &str) -> String {
    let start = cut(name, 80);
    if start.len() == name.len() {
        return quoted(name);
    }
    quoted(&format!("{}…", start.trim_end()))
}

/// So much of a line says what kind of line it is. The rest can be a whole post.
const START: usize = 48;

/// How the reason starts when it is the app that wants to know who is there.
pub const CHECKED: &str = "The app checks who is there";

const PASSWORD: &str = "The app asks for a password.";

/// Whether a task stopped with a reason that `for_person` gave.
pub fn is_for_person(reason: Option<&str>) -> bool {
    reason.is_some_and(|reason| reason == PASSWORD || reason.starts_with(CHECKED))
}

/// Why this screen is for a person. A task never gets past a check that is there
/// to keep programs out, and never signs in.
pub fn for_person<'a>(
    labels: impl IntoIterator<Item = &'a str>,
    layers: &[Layer],
) -> Option<String> {
    if layers.iter().any(|layer| layer.password) {
        return Some(PASSWORD.into());
    }
    let mut labels = labels.into_iter().map(|label| cut(label.trim(), START));
    let check = labels.find(|label| CHECKS.iter().any(|is| is.is_match(label)))?;
    Some(format!("{CHECKED}: {}.", quoted(cut(check, 80))))
}

const WEIGHTY: &str = " \
    send post publish share tweet repost retweet reply comment follow unfollow like subscribe unsubscribe join invite \
    buy pay purchase order checkout donate tip transfer withdraw deposit book reserve bid \
    forward connect decline leave upgrade \
    delete remove erase reset uninstall deactivate block report discard archive wipe logout signout \
    confirm submit accept agree allow authorize authorise approve install call dial \
    envoyer publier partager commenter suivre aimer abonner payer acheter commander réserver virer \
    répondre désabonner aime inscrire \
    transférer refuser quitter résilier abandonner archiver vider déconnecter déconnexion \
    supprimer effacer bloquer signaler confirmer soumettre accepter autoriser installer appeler ";
/// Words that only say so together: "Clear" alone mostly empties a search field.
const PHRASES: &[(&str, &[&str])] = &[
    ("check", &["out"]),
    ("sign", &["up", "out", "off"]),
    ("log", &["out", "off"]),
    ("free", &["trial"]),
    ("essai", &["gratuit"]),
    ("empty", &["trash", "bin", "the"]),
    (
        "clear",
        &[
            "all",
            "data",
            "history",
            "storage",
            "chat",
            "app",
            "browsing",
            "everything",
        ],
    ),
    (
        "cancel",
        &[
            "subscription",
            "membership",
            "plan",
            "order",
            "booking",
            "reservation",
            "my",
            "your",
        ],
    ),
    ("annuler", &["l", "la", "mon"]),
];
const LEAD: &str = " yes ok okay oui please tap double click press to and continue i want ";

fn lists(list: &str, word: &str) -> bool {
    list.contains(&format!(" {word} "))
}

fn words(name: &str) -> Vec<String> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| pattern(r"\p{L}+"));
    let name = name.nfc().collect::<String>().to_lowercase();
    WORD.find_iter(&name)
        .map(|word| word.as_str().to_owned())
        .collect()
}

/// A button whose name says it does something that cannot be taken back, or that
/// others will see. A long name is mostly a row of a list, which can mention
/// anything, so it counts only when it starts with such a word.
pub fn is_weighty(name: &str) -> bool {
    let words = words(cut(name, START));
    let says = |i: usize| {
        let next = words.get(i + 1);
        let phrase = |(first, then): &(&str, &[&str])| {
            *first == words[i] && next.is_some_and(|next| then.contains(&next.as_str()))
        };
        lists(WEIGHTY, &words[i]) || PHRASES.iter().any(phrase)
    };
    if words.len() <= 5 {
        return (0..words.len()).any(says);
    }
    words
        .iter()
        .position(|word| !lists(LEAD, word))
        .is_some_and(says)
}

/// What an owner who gave the goal has agreed to with it. Others see it, but it
/// costs nothing and takes nothing away.
const ROUTINE: &str = " \
    send post publish share tweet repost retweet reply comment follow unfollow like subscribe unsubscribe join \
    envoyer publier partager commenter suivre aimer aime répondre abonner désabonner ";
/// Of those, the ones that some apps also use for money.
const PAYABLE: &str = " send subscribe join envoyer abonner ";

/// Whether a button that counts can be pressed without asking. Every word of it
/// that counts must be routine, and nothing may say that it moves money or gives
/// away where somebody is.
pub fn is_routine(name: &str, layers: &[Layer]) -> bool {
    static MONEY: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?i)\p{Sc}|\b(?:usd|eur|cad|gbp|btc|eth|sol|usdc|usdt|money|cash|wallet|bank|pay|payment|balance|trial|argent|portefeuille|banque|paiement|virement|solde|essai)\b",
        )
    });
    static PRIVATE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?i)\b(?:location|position|code|password|contacts?)\b"));
    let words = words(name);
    let counts: Vec<&String> = words.iter().filter(|word| is_weighty(word)).collect();
    let phrase = words.windows(2).any(|two| {
        let says = |(first, then): &(&str, &[&str])| *first == two[0] && then.contains(&&*two[1]);
        PHRASES.iter().any(says)
    });
    let payable = counts.iter().any(|word| lists(PAYABLE, word));
    let money = |layer: &Layer| {
        let label = layer.label.as_str().unwrap_or_default();
        MONEY.is_match(label) || MONEY.is_match(&layer.name)
    };
    !counts.is_empty()
        && counts.iter().all(|word| lists(ROUTINE, word))
        && !phrase
        && !MONEY.is_match(name)
        && !PRIVATE.is_match(name)
        && !(payable && layers.iter().any(money))
}

/// A button that says nothing of what it does, so that somebody has to read the
/// screen around it first.
pub fn is_vague(role: &str, name: &str) -> bool {
    const VAGUE: &str =
        " ok okay yes oui continue continuer proceed next suivant done terminer finish daccord ";
    let plain: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
    name == role || plain.is_empty() || lists(VAGUE, &plain.to_lowercase())
}

/// A field where Enter only looks something up. A field to write in can have such
/// a word in it too, from the name of a person or a group: "Message Findlay".
pub fn is_search(name: &str) -> bool {
    const WRITES: &str = " message messages msg comment reply write say tell post caption tweet chat note \
        send email mail text review feedback répondre réponse écrire écrivez commentaire commenter envoyer ";
    let words = words(name);
    let searches = |word: &String| {
        word.starts_with("search")
            || word.starts_with("url")
            || lists(" find recherche rechercher chercher ", word)
    };
    let address = words
        .windows(2)
        .any(|two| two == ["address", "bar"] || two == ["web", "address"]);
    words.first().is_some_and(searches)
        || (address || words.iter().any(searches)) && !words.iter().any(|word| lists(WRITES, word))
}

/// Text read off a picture without the phone's own clock, which changes by itself.
pub fn steady<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    static CLOCK: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?i)^\s*[0-9]{1,2}:[0-9]{2}(?:\s?[ap]\.?m\.?)?\s*$"));
    texts
        .into_iter()
        .filter(|text| !CLOCK.is_match(text))
        .collect()
}

/// What a touch at a point would land on: the smallest layer there that takes
/// touches, else the smallest with a name.
pub fn hit_at(layers: &[Layer], x: i64, y: i64) -> Target {
    let mut there: Vec<&Layer> = layers
        .iter()
        .filter(|layer| layer.frame.holds(x as f64, y as f64))
        .collect();
    let size = |layer: &Layer| layer.frame.w * layer.frame.h;
    there.sort_by(|a, b| size(a).total_cmp(&size(b)));
    let named = |layer: &&&Layer| layer.label.as_str().is_some_and(|label| !label.is_empty());
    let hit = there
        .iter()
        .find(|layer| layer.clickable)
        .or_else(|| there.iter().find(named));
    hit.map_or_else(Target::default, |layer| Target {
        name: layer.name.clone(),
        role: layer.role.clone(),
    })
}

/// The name that makes a touch at a point count, when it is not the name of what
/// was chosen: a price in a "Pay" button presses the button, and a button can be
/// named by its price while the "Pay" is a second text in it.
pub fn weighty_at(layers: &[Layer], x: i64, y: i64, look: (f64, f64)) -> Option<String> {
    let size = |layer: &Layer| layer.frame.w * layer.frame.h;
    let takes = |x: f64, y: f64| {
        layers
            .iter()
            .filter(|layer| layer.clickable && layer.frame.holds(x, y))
            .min_by(|a, b| size(a).total_cmp(&size(b)))
    };
    let (x, y) = (x as f64, y as f64);
    let button = takes(x, y).filter(|button| button.role != "textbox")?;
    if is_weighty(&button.name) {
        return Some(button.name.clone());
    }
    // A box this large holds a page and not one button, so only the text under
    // the finger says what it does.
    let page = size(button) * 4.0 > look.0 * look.1;
    // The row of a message or an order has texts that mention anything, so in a
    // box with a name of its own only a few words count.
    let most = if words(&button.name).is_empty() {
        usize::MAX
    } else {
        3
    };
    layers
        .iter()
        .filter(|text| !text.clickable && text.role != "textbox")
        .filter(|text| !page || text.frame.holds(x, y))
        .filter(|text| {
            let frame = &text.frame;
            takes(frame.x + frame.w / 2.0, frame.y + frame.h / 2.0)
                .is_some_and(|taker| std::ptr::eq(taker, button))
        })
        .filter_map(|text| text.label.as_str())
        .find(|label| words(label).len() <= most && is_weighty(label))
        .map(str::to_owned)
}

/// What the screen says around a button: whose it is, or which post.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Around {
    /// The texts that go with it, in reading order.
    pub near: Vec<String>,
    /// The text at the top of the screen, mostly the name of the page or chat.
    pub top: String,
}

/// Read from the screen and not told by a model, which can be wrong about whom
/// it is about to follow.
pub fn around(layers: &[Layer], at: Option<(i64, i64)>) -> Around {
    const WAYS: &str = " back up close menu more options search home cancel ";
    /// What a button says once it was pressed.
    const PRESSED: &str = " following followed liked unlike requested subscribed joined ";
    let label = |layer: &Layer| layer.label.as_str().unwrap_or_default().trim().to_owned();
    let is_text = |layer: &Layer| {
        let label = label(layer);
        let words = words(&label);
        let way = layer.clickable
            && words.len() <= 3
            && words
                .iter()
                .all(|word| lists(WAYS, word) || word == "navigate");
        layer.role != "textbox"
            && label.chars().any(char::is_alphanumeric)
            && !(way || layer.clickable && is_weighty(&label))
    };
    let says = |layer: &Layer| cut(&label(layer), 200).to_owned();
    let mut around = Around::default();
    let top = layers
        .iter()
        .filter(|layer| is_text(layer) && !words(&label(layer)).is_empty())
        .min_by(|a, b| {
            (a.frame.y, a.frame.x)
                .partial_cmp(&(b.frame.y, b.frame.x))
                .unwrap_or(Ordering::Equal)
        });
    around.top = top.map(says).unwrap_or_default();
    let Some((x, y)) = at.map(|(x, y)| (x as f64, y as f64)) else {
        return around;
    };
    let size = |i: &usize| layers[*i].frame.w * layers[*i].frame.h;
    let under = (0..layers.len()).filter(|i| layers[*i].frame.holds(x, y));
    let pressed = |i: &usize| layers[*i].clickable || layers[*i].role == "textbox";
    let Some(button) = under
        .clone()
        .filter(pressed)
        .min_by(|a, b| size(a).total_cmp(&size(b)))
        .or_else(|| under.min_by(|a, b| size(a).total_cmp(&size(b))))
    else {
        return around;
    };
    let up = |i: usize| layers[i].parent.filter(|parent| *parent < i);
    let holds = |outer: usize, i: usize| iter::successors(Some(i), |i| up(*i)).any(|i| i == outer);
    let name = layers[button].name.to_lowercase();
    // Where the texts of the next row or post begin.
    let (w, h) = (layers[button].frame.w, layers[button].frame.h);
    let ends = |layer: &Layer| {
        let other = words(&layer.name);
        let same = |word: &String| cut(word, 4) == cut(&name, 4) || lists(PRESSED, word);
        // Another of its kind, as the chats in a list are.
        let twin = (layer.frame.w - w).abs() <= 1.0 && (layer.frame.h - h).abs() <= 1.0;
        layer.clickable
            && (twin
                || other.len() <= 5 && (is_weighty(&layer.name) || other.first().is_some_and(same)))
    };
    let gather = |inside: &mut dyn Iterator<Item = usize>| {
        let mut found: Vec<usize> = Vec::new();
        for i in inside {
            if ends(&layers[i]) {
                if !found.is_empty() {
                    break;
                }
            } else if is_text(&layers[i]) {
                found.push(i);
            }
        }
        found
    };
    // The boxes around it, from the smallest, and then the whole screen.
    let boxes = iter::successors(up(button), |i| up(*i))
        .map(Some)
        .chain([None]);
    let mut found = Vec::new();
    for outer in boxes {
        let inside = |i: &usize| outer.is_none_or(|outer| holds(outer, *i)) && !holds(button, *i);
        found = gather(&mut (0..button).rev().filter(inside));
        found.reverse();
        if found.is_empty() {
            found = gather(&mut (button + 1..layers.len()).filter(inside));
        }
        // A row of buttons only says what else can be done.
        let plain = |i: &usize| !layers[*i].clickable && !words(&label(&layers[*i])).is_empty();
        if found.iter().any(plain) {
            break;
        }
    }
    // A price or a second name in the button itself.
    let own = |i: &usize| {
        holds(button, *i) && is_text(&layers[*i]) && label(&layers[*i]) != layers[button].name
    };
    found.extend((button + 1..layers.len()).filter(own));
    // Who wrote it comes first, and what it is about last.
    if found.len() > 4 {
        found.drain(2..found.len() - 2);
    }
    for text in found.into_iter().map(|i| says(&layers[i])) {
        if !around.near.contains(&text) {
            around.near.push(text);
        }
    }
    // Told apart already, unless it is all there is.
    if around.near.len() > 1 {
        let top = &around.top;
        around.near.retain(|text| text != top);
    }
    around
}

/// What the owner is asked, with whom or what it is about.
pub fn asks(proposal: &Value) -> String {
    let name = proposal["name"].as_str().unwrap_or_default();
    let near = proposal["near"].as_array().into_iter().flatten();
    let near: Vec<String> = near.filter_map(Value::as_str).map(called).collect();
    let beside = match near.as_slice() {
        [] => String::new(),
        near => format!(", next to {}", near.join(" and ")),
    };
    let above = match proposal["top"].as_str() {
        Some(top) if !top.is_empty() && !near.contains(&called(top)) => {
            format!(", with {} at the top of the screen", called(top))
        }
        _ => String::new(),
    };
    format!("{name}{beside}{above}")
}

/// The names of all that a finger passes over on its way.
pub fn names_along(layers: &[Layer], from: (i64, i64), to: (i64, i64)) -> Vec<String> {
    let part = |a: i64, b: i64, i: i32| a as f64 + (b - a) as f64 * f64::from(i) / 20.0;
    let passed = |layer: &&Layer| {
        (0..=20).any(|i| {
            layer
                .frame
                .holds(part(from.0, to.0, i), part(from.1, to.1, i))
        })
    };
    let named = layers.iter().filter(|layer| !layer.name.is_empty());
    named
        .filter(passed)
        .map(|layer| layer.name.clone())
        .collect()
}

/// From where to where a line goes across the screen.
pub fn width_of(layers: &[Layer], line: &Line) -> Option<(f64, f64)> {
    let near = |middle: f64, at: i64| (middle - at as f64).abs() <= 1.0;
    let same = |layer: &&Layer| {
        let f = &layer.frame;
        layer.role == line.role && near(f.x + f.w / 2.0, line.x) && near(f.y + f.h / 2.0, line.y)
    };
    layers
        .iter()
        .find(same)
        .map(|layer| (layer.frame.x, layer.frame.x + layer.frame.w))
}

/// What is at a point by the text read off the picture, for a screen that lists
/// nothing: the nearest text a finger there would be taken to mean.
pub fn text_at(read: &[Spot], x: i64, y: i64, width: u32, height: u32) -> Target {
    let far = |spot: &&Spot| {
        let (a, b) = spot.at?;
        let (dx, dy) = ((a - x).abs() as f64, (b - y).abs() as f64);
        (dx < f64::from(width) * 0.25 && dy < f64::from(height) * 0.03).then(|| dx.hypot(dy))
    };
    let near = read.iter().filter_map(|spot| Some((far(&spot)?, spot)));
    near.min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or_else(Target::default, |(_, spot)| Target {
            name: spot.text.clone(),
            role: String::new(),
        })
}
