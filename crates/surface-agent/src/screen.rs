//! What the rules need to know about a screen. The model is not asked about any
//! of this: whatever it says, these hold.
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::LazyLock;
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

/// How the reason starts when it is the app that wants to know who is there.
pub const CHECKED: &str = "The app checks who is there";

/// Why this screen is for a person. A task never gets past a check that is there
/// to keep programs out, and never signs in.
pub fn for_person<'a>(
    labels: impl IntoIterator<Item = &'a str>,
    layers: &[Layer],
) -> Option<String> {
    if layers.iter().any(|layer| layer.password) {
        return Some("The app asks for a password.".into());
    }
    let mut labels = labels.into_iter().map(str::trim);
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
const LEAD: &str = " yes ok okay oui please tap double click press to and continue ";

fn lists(list: &str, word: &str) -> bool {
    list.contains(&format!(" {word} "))
}

/// A button whose name says it does something that cannot be taken back, or that
/// others will see. A long name is mostly a row of a list, which can mention
/// anything, so it counts only when it starts with such a word.
pub fn is_weighty(name: &str) -> bool {
    static WORD: LazyLock<Regex> = LazyLock::new(|| pattern(r"\p{L}+"));
    let name = name.nfc().collect::<String>().to_lowercase();
    let words: Vec<&str> = WORD.find_iter(&name).map(|word| word.as_str()).collect();
    let says = |i: usize| {
        let next = words.get(i + 1);
        let phrase = |(first, then): &(&str, &[&str])| {
            *first == words[i] && next.is_some_and(|next| then.contains(next))
        };
        lists(WEIGHTY, words[i]) || PHRASES.iter().any(phrase)
    };
    if words.len() <= 5 {
        return (0..words.len()).any(says);
    }
    words
        .iter()
        .position(|word| !lists(LEAD, word))
        .is_some_and(says)
}

/// A button that says nothing of what it does, so that somebody has to read the
/// screen around it first.
pub fn is_vague(role: &str, name: &str) -> bool {
    const VAGUE: &str =
        " ok okay yes oui continue continuer proceed next suivant done terminer finish daccord ";
    let plain: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
    name == role || plain.is_empty() || lists(VAGUE, &plain.to_lowercase())
}

pub fn is_search(name: &str) -> bool {
    let name = name.to_lowercase();
    [
        "search",
        "find",
        "url",
        "address bar",
        "web address",
        "recherche",
        "chercher",
    ]
    .iter()
    .any(|word| name.contains(word))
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
