//! What an app shows, read from the phone's accessibility tree
//! (`uiautomator dump`). Frames are in the phone's own pixels.

use serde_json::{json, Value};

#[derive(Clone, Debug, Default)]
pub struct Layer {
    pub id: usize,
    pub parent: Option<usize>,
    pub class: String,
    pub text: String,
    pub description: String,
    pub hint: String,
    pub resource: String,
    pub package: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub clickable: bool,
    pub scrollable: bool,
    pub enabled: bool,
    pub focused: bool,
    pub checked: bool,
    pub password: bool,
    /// How many characters the text has. A password's text is left out, but a
    /// field has to be emptied before it is filled anew. Not for anybody else.
    pub(crate) length: usize,
    pub children: Vec<usize>,
}

impl Layer {
    /// How many characters the field holds. An empty one shows its hint as text.
    pub(crate) fn held(&self) -> usize {
        if !self.text.is_empty() && self.text == self.hint {
            0
        } else {
            self.length
        }
    }

    pub fn role(&self) -> &'static str {
        let class = self.class.rsplit('.').next().unwrap_or("");
        match class {
            _ if class.contains("EditText") => "textbox",
            _ if class.contains("CheckBox")
                || class.contains("Switch")
                || class.contains("RadioButton") =>
            {
                "checkbox"
            }
            _ if class.contains("Button") => "button",
            _ if self.scrollable => "scrollview",
            _ if class.contains("Image") => "image",
            _ if class.contains("TextView") => "text",
            _ => "view",
        }
    }

    pub fn label(&self) -> &str {
        [&self.text, &self.description, &self.hint]
            .into_iter()
            .find(|text| !text.is_empty())
            .map_or("", |text| text)
    }

    /// `send` for `org.example:id/send`.
    pub fn short_id(&self) -> &str {
        self.resource.rsplit('/').next().unwrap_or("")
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }

    /// How far a point is inside, or below 0 how far outside.
    fn depth(&self, x: f32, y: f32) -> f32 {
        (x - self.x)
            .min(self.x + self.w - x)
            .min(y - self.y)
            .min(self.y + self.h - y)
    }

    fn covers(&self, other: &Layer) -> bool {
        self.x <= other.x
            && self.y <= other.y
            && self.x + self.w >= other.x + other.w
            && self.y + self.h >= other.y + other.h
    }
}

#[derive(Clone, Debug, Default)]
pub struct Query {
    pub test_id: String,
    pub role: String,
    pub label: String,
    pub contains: String,
}

impl Query {
    pub fn read(value: Option<&Value>) -> Self {
        let get = |name: &str| {
            value
                .and_then(|v| v.get(name))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        Self {
            test_id: get("testID"),
            role: get("role"),
            label: get("label"),
            contains: get("contains"),
        }
    }

    pub fn is_set(&self) -> bool {
        [&self.test_id, &self.role, &self.label, &self.contains]
            .iter()
            .any(|text| !text.is_empty())
    }

    fn matches(&self, layer: &Layer) -> bool {
        (self.test_id.is_empty()
            || layer.resource == self.test_id
            || layer.short_id() == self.test_id)
            && (self.role.is_empty() || layer.role() == self.role)
            && (self.label.is_empty()
                || layer.text == self.label
                || layer.description == self.label)
            && (self.contains.is_empty()
                || layer.text.contains(&self.contains)
                || layer.description.contains(&self.contains))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Layers {
    pub all: Vec<Layer>,
}

impl Layers {
    pub fn parse(dump: &str) -> Result<Self, String> {
        let (Some(start), Some(end)) = (dump.find('<'), dump.rfind('>')) else {
            return Err(dump
                .trim()
                .lines()
                .next()
                .unwrap_or("the phone sent no layers")
                .to_string());
        };
        let doc = roxmltree::Document::parse(&dump[start..=end])
            .map_err(|err| format!("unreadable layers: {err}"))?;
        let mut layers = Self::default();
        for node in doc
            .root_element()
            .children()
            .filter(|node| node.has_tag_name("node"))
        {
            layers.add(node, None);
        }
        Ok(layers)
    }

    fn add(&mut self, node: roxmltree::Node, parent: Option<usize>) {
        let get = |name: &str| node.attribute(name).unwrap_or("").to_string();
        let is = |name: &str| node.attribute(name) == Some("true");
        let [x0, y0, x1, y1] = bounds(&get("bounds"));
        let id = self.all.len();
        let password = is("password");
        self.all.push(Layer {
            id,
            parent,
            class: get("class"),
            text: if password { String::new() } else { get("text") },
            description: get("content-desc"),
            hint: get("hint"),
            resource: get("resource-id"),
            package: get("package"),
            x: x0,
            y: y0,
            w: (x1 - x0).max(0.0),
            h: (y1 - y0).max(0.0),
            clickable: is("clickable"),
            scrollable: is("scrollable"),
            enabled: is("enabled"),
            focused: is("focused"),
            checked: is("checked"),
            password,
            length: get("text").chars().count(),
            children: Vec::new(),
        });
        if let Some(parent) = parent {
            self.all[parent].children.push(id);
        }
        for child in node.children().filter(|child| child.has_tag_name("node")) {
            self.add(child, Some(id));
        }
    }

    /// Nothing here can be read or touched.
    pub fn is_empty(&self) -> bool {
        !self
            .all
            .iter()
            .any(|layer| layer.clickable || layer.scrollable || !layer.label().is_empty())
    }

    pub fn find(&self, query: &Query) -> Option<&Layer> {
        self.all
            .iter()
            .find(|layer| layer.w > 0.0 && layer.h > 0.0 && query.matches(layer))
    }

    /// What has this name, the nearest to a point when several do.
    pub fn named(&self, name: &str, (x, y): (f32, f32)) -> Option<&Layer> {
        let far = |layer: &Layer| (layer.center().0 - x).hypot(layer.center().1 - y);
        self.all
            .iter()
            .filter(|layer| layer.w > 0.0 && layer.h > 0.0 && self.name(layer) == name)
            .min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// The innermost layer at a point.
    pub fn at(&self, x: f32, y: f32) -> Option<&Layer> {
        let inside = |layer: &&Layer| {
            x >= layer.x && y >= layer.y && x < layer.x + layer.w && y < layer.y + layer.h
        };
        self.all
            .iter()
            .filter(inside)
            .min_by(|a, b| (a.w * a.h).total_cmp(&(b.w * b.h)))
    }

    /// Where to touch a layer: its middle or, when something else there would take
    /// the touch, the place furthest from everything else. The layers do not say
    /// reliably which of two that overlap is on top.
    pub fn spot(&self, layer: &Layer) -> (f32, f32) {
        let center = layer.center();
        let others: Vec<&Layer> = self
            .all
            .iter()
            .filter(|other| {
                (other.clickable || other.role() == "textbox")
                    && other.w > 0.0
                    && other.h > 0.0
                    && other.id != layer.id
                    && !other.covers(layer)
                    && !self.is_inside(layer, other)
            })
            .collect();
        // How far a point is from the edge and from all others, below 0 in one.
        let room = |(x, y): (f32, f32)| {
            others
                .iter()
                .map(|other| -other.depth(x, y))
                .fold(layer.depth(x, y), f32::min)
        };
        if room(center) > 0.0 {
            return center;
        }
        const STEPS: u8 = 24;
        let part = |step: u8| (f32::from(step) + 0.5) / f32::from(STEPS);
        (0..STEPS)
            .flat_map(|row| (0..STEPS).map(move |column| (column, row)))
            .map(|(column, row)| {
                (
                    layer.x + layer.w * part(column),
                    layer.y + layer.h * part(row),
                )
            })
            .map(|at| (room(at), at))
            .filter(|(room, _)| *room >= 4.0)
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(center, |(_, at)| at)
    }

    fn is_inside(&self, layer: &Layer, box_around: &Layer) -> bool {
        std::iter::successors(layer.parent, |id| self.all[*id].parent).any(|id| id == box_around.id)
    }

    /// What a person would call it, on one line: a post is named by all it says.
    /// Never what was typed into a field.
    pub fn name(&self, layer: &Layer) -> String {
        if layer.role() == "textbox" {
            let name = [
                layer.hint.as_str(),
                layer.description.as_str(),
                layer.short_id(),
            ];
            return cut(name
                .into_iter()
                .find(|text| !text.is_empty())
                .unwrap_or("the text field"));
        }
        // A box that only holds others is named by its id or kind, not by the
        // first text inside, or a whole screen would share one name.
        if layer.label().is_empty() && !layer.clickable && !layer.children.is_empty() {
            let kind = layer.class.rsplit('.').next().unwrap_or("");
            return cut([layer.short_id(), kind, "view"]
                .into_iter()
                .find(|text| !text.is_empty())
                .unwrap_or("view"));
        }
        let mut queue = vec![layer.id];
        while let Some(id) = queue.pop() {
            if !self.all[id].label().is_empty() && self.all[id].role() != "textbox" {
                return cut(self.all[id].label());
            }
            queue.extend(self.all[id].children.iter().rev());
        }
        cut(if layer.short_id().is_empty() {
            layer.role()
        } else {
            layer.short_id()
        })
    }

    /// What an agent can act on or read, one short line each: a whole screen in
    /// a fraction of the size of every layer. The layers are in the same order.
    pub fn targets(&self) -> (Vec<&Layer>, String) {
        let mut found: Vec<(&Layer, String)> = Vec::new();
        let mut inside: Vec<Option<usize>> = vec![None; self.all.len()];
        for layer in &self.all {
            // The nearest listed box around it.
            let around = layer.parent.and_then(|parent| inside[parent]);
            inside[layer.id] = around;
            let field = layer.role() == "textbox";
            let acts = layer.clickable || field || layer.role() == "checkbox";
            if layer.w < 8.0 || layer.h < 8.0 || !(acts || !layer.label().is_empty()) {
                continue;
            }
            let name = self.name(layer);
            // Text in a button is already the button's name.
            let said = |around: usize| {
                let all = &found[around].1;
                // A number or a word is in many a long text without being it.
                all.contains(&name)
                    && (all.chars().count() <= SHORT || short(all).contains(&short(&name)))
            };
            if !acts && around.is_some_and(said) {
                continue;
            }
            inside[layer.id] = Some(found.len());
            found.push((layer, name));
        }
        let line = |(index, (layer, name)): (usize, &(&Layer, String))| {
            let (x, y) = self.spot(layer);
            let mut line = format!(
                "{} {} \"{}\" at {x:.0},{y:.0}",
                index + 1,
                if layer.clickable && layer.role() == "view" {
                    "button"
                } else {
                    layer.role()
                },
                name.replace('"', "'")
            );
            for (is, word) in [
                (layer.checked, " on"),
                (layer.focused, " focused"),
                (!layer.enabled, " disabled"),
            ] {
                if is {
                    line += word;
                }
            }
            // An agent has to know that its text arrived, though not what a
            // field holds, nor how long a password is.
            match layer.held() {
                0 => {}
                _ if layer.role() != "textbox" => {}
                _ if layer.password => line += " filled",
                1 => line += " holding 1 character",
                held => line += &format!(" holding {held} characters"),
            }
            line
        };
        let text: Vec<String> = found.iter().enumerate().map(line).collect();
        (
            found.into_iter().map(|(layer, _)| layer).collect(),
            text.join("\n"),
        )
    }

    pub fn json(&self) -> Value {
        let layer = |layer: &Layer| {
            json!({
                "id": layer.id, "parent": layer.parent, "role": layer.role(), "name": self.name(layer),
                "label": layer.label(), "testID": layer.short_id(), "class": layer.class,
                "frame": {"x": layer.x, "y": layer.y, "w": layer.w, "h": layer.h},
                "clickable": layer.clickable, "scrollable": layer.scrollable, "enabled": layer.enabled,
                "focused": layer.focused, "checked": layer.checked, "password": layer.password,
            })
        };
        Value::Array(self.all.iter().map(layer).collect())
    }
}

/// Long enough for what a whole screen can show of one text.
const LONGEST: usize = 2000;
const SHORT: usize = 48;

fn cut(text: &str) -> String {
    clip(text, LONGEST)
}

/// A name to show among other words.
pub(crate) fn short(text: &str) -> String {
    clip(text, SHORT)
}

fn clip(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most {
        return line;
    }
    let start: String = line.chars().take(most - 1).collect();
    format!("{}…", start.trim_end())
}

/// `[0,66][1080,2400]`
fn bounds(text: &str) -> [f32; 4] {
    let mut out = [0.0; 4];
    let numbers = text
        .split(['[', ']', ','])
        .filter_map(|part| part.parse().ok());
    out.iter_mut()
        .zip(numbers)
        .for_each(|(slot, number)| *slot = number);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: &str = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><hierarchy rotation="0"><node text="" resource-id="" class="android.widget.FrameLayout" package="org.chat" content-desc="" clickable="false" enabled="true" bounds="[0,0][1080,2400]"><node text="" resource-id="org.chat:id/row" class="android.view.ViewGroup" content-desc="" clickable="true" enabled="true" bounds="[0,200][1080,400]"><node text="Priya &amp; Sam" resource-id="" class="android.widget.TextView" content-desc="" clickable="false" enabled="true" bounds="[200,220][700,280]" /></node><node text="my secret" resource-id="org.chat:id/code" class="android.widget.EditText" content-desc="" password="true" clickable="true" enabled="true" focused="true" bounds="[0,2200][900,2400]" /></node></hierarchy>UI hierchary dumped to: /dev/tty"#;

    #[test]
    fn a_dump_becomes_layers_that_can_be_found() {
        let layers = Layers::parse(DUMP).unwrap();
        assert_eq!(layers.all.len(), 4);
        let query = |value: Value| {
            layers
                .find(&Query::read(Some(&value)))
                .map(|layer| layer.id)
        };
        assert_eq!(query(json!({"contains": "Priya"})), Some(2));
        assert_eq!(query(json!({"testID": "row"})), Some(1));
        assert_eq!(
            query(json!({"testID": "org.chat:id/code", "role": "textbox"})),
            Some(3)
        );
        assert_eq!(query(json!({"label": "Priya"})), None);
        assert_eq!(layers.all[2].center(), (450.0, 250.0));
        assert_eq!(layers.at(450.0, 250.0).unwrap().id, 2);
        assert_eq!(layers.at(20.0, 300.0).unwrap().id, 1);
        assert!(!layers.is_empty());
        let starting = boxes(r#"<node class="android.widget.FrameLayout" bounds="[0,0][9,9]" />"#);
        assert!(starting.is_empty());
    }

    #[test]
    fn a_row_is_named_by_its_text_and_a_field_never_shows_its_value() {
        let layers = Layers::parse(DUMP).unwrap();
        assert_eq!(layers.name(&layers.all[1]), "Priya & Sam");
        assert_eq!(layers.name(&layers.all[3]), "code");
        assert_eq!(layers.name(&layers.all[0]), "FrameLayout");
        assert!(!layers.json().to_string().contains("secret"));
    }

    #[test]
    fn an_agent_gets_a_short_numbered_list() {
        let layers = Layers::parse(DUMP).unwrap();
        let (targets, text) = layers.targets();
        assert_eq!(
            text,
            "1 button \"Priya & Sam\" at 540,300\n2 textbox \"code\" at 450,2300 focused filled"
        );
        assert_eq!(targets[1].id, 3);
    }

    #[test]
    fn an_agent_can_tell_a_filled_field_from_an_empty_one() {
        let line = |text: &str| {
            let field = format!(
                r#"<node class="android.widget.EditText" text="{text}" hint="What is new?" clickable="true" enabled="true" bounds="[0,0][90,90]" />"#
            );
            boxes(&field).targets().1
        };
        let empty = r#"1 textbox "What is new?" at 45,45"#;
        assert_eq!(line("What is new?"), empty);
        assert_eq!(line(""), empty);
        assert_eq!(line("été 🎄"), format!("{empty} holding 5 characters"));
    }

    #[test]
    fn a_long_text_is_given_whole() {
        let post = format!("{}the code is K113", "so many words ".repeat(20));
        let inner = [post.as_str(), "11", "Reply"].map(|text| {
            format!(r#"<node class="android.widget.TextView" text="{text}" enabled="true" bounds="[0,0][90,90]" />"#)
        });
        let layers = boxes(&button(&post, "[0,0][900,900]", &inner.concat()));
        let (_, text) = layers.targets();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines.len(),
            3,
            "the text of the button is there once: {text}"
        );
        assert!(lines[0].contains("the code is K113\""), "{text}");
        assert!(lines[1].contains("\"11\""), "a count is not lost: {text}");
        assert_eq!(short(&post).chars().last(), Some('…'));
        let book = boxes(&button(&"word ".repeat(9000), "[0,0][900,900]", ""));
        assert!(book.targets().1.len() < 2100);
    }

    fn boxes(nodes: &str) -> Layers {
        Layers::parse(&format!("<hierarchy>{nodes}</hierarchy>")).unwrap()
    }

    fn button(name: &str, bounds: &str, inner: &str) -> String {
        format!(
            r#"<node class="android.widget.Button" content-desc="{name}" clickable="true" enabled="true" bounds="{bounds}">{inner}</node>"#
        )
    }

    /// As in Telegram: the send button reaches under the one that attaches a file.
    #[test]
    fn a_covered_button_is_touched_where_nothing_covers_it() {
        let attach = button("Attach", "[824,1498][950,1624]", "");
        let send = button("Send", "[809,1498][1051,1624]", "");
        for nodes in [format!("{attach}{send}"), format!("{send}{attach}")] {
            let layers = boxes(&nodes);
            let send = layers.all.iter().find(|l| l.description == "Send").unwrap();
            let (x, y) = layers.spot(send);
            assert!(x > 970.0 && x < 1031.0, "clear of both edges: {x}");
            assert!((1520.0..1602.0).contains(&y), "{y}");
            let (_, text) = layers.targets();
            assert!(
                text.contains(&format!("\"Send\" at {x:.0},{y:.0}")),
                "{text}"
            );
        }
    }

    #[test]
    fn a_row_is_touched_beside_the_button_in_it() {
        let layers = boxes(&button(
            "Row",
            "[0,0][1000,200]",
            &button("Play", "[450,50][550,150]", ""),
        ));
        let (x, y) = layers.spot(&layers.all[0]);
        assert!(
            !(450.0..550.0).contains(&x) || !(50.0..150.0).contains(&y),
            "{x},{y}"
        );
        assert_eq!(layers.spot(&layers.all[1]), (500.0, 100.0));
    }

    #[test]
    fn the_middle_stays_the_place_to_touch_when_it_is_free_or_all_is_covered() {
        let beside =
            boxes(&(button("A", "[0,0][300,100]", "") + &button("B", "[250,0][600,100]", "")));
        assert_eq!(beside.spot(&beside.all[0]), (150.0, 50.0));
        let under =
            boxes(&(button("A", "[100,0][300,100]", "") + &button("Sheet", "[0,0][600,900]", "")));
        assert_eq!(under.spot(&under.all[0]), (200.0, 50.0));
    }

    #[test]
    fn a_dump_that_failed_says_why() {
        let err = Layers::parse("ERROR: could not get idle state.\n").unwrap_err();
        assert!(err.contains("idle state"), "{err}");
    }
}
