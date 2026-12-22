//! Selectors are screen-scoped. Stable keys prefer explicit test IDs; unkeyed
//! elements use a structural path. Supply the observed revision for stale checks.
use crate::session::{Query, Session};
use serde_json::{json, Value};
use surface_core::{hit_test, role_name, Color, Widget};

impl Session {
    pub fn observation(&self) -> Value {
        json!({"tree": self.tree_json(), "screen": self.screen(), "idle": !self.animating(), "revision": self.revision})
    }

    pub fn tree_json(&self) -> Value {
        self.node_json(self.surface.root)
    }

    fn node_json(&self, id: usize) -> Value {
        let node = &self.surface.nodes[id];
        let frame = node.frame;
        let visible = self.visible(id);
        let actionable = self.action_owner(id).is_some() && visible && self.reachable(id);
        let value = match &node.widget {
            Widget::TextField { value, .. } => Some(value),
            _ => None,
        };
        json!({
            "id":id,"key":self.keys[id],"role":role_name(&node.widget),
            "label":node.a11y_label(),"value":value,"testID":node.test_id,
            "frame":{"x":frame.x,"y":frame.y,"w":frame.w,"h":frame.h},
            "visible":visible,"focused":node.focused(),"actionable":actionable,
            "children":node.children.iter().map(|&i|self.node_json(i)).collect::<Vec<_>>()
        })
    }

    /// Whether a person looking at the screen sees it.
    pub(crate) fn visible(&self, id: usize) -> bool {
        let node = &self.surface.nodes[id];
        let top = node.frame.intersect(node.clip).y;
        let covered = self.keyboard.up != Some(id)
            && self.keyboard_top().is_some_and(|keys| top + 0.5 >= keys);
        self.shown(id) && !covered
    }

    /// Whether it is drawn, though the keyboard may cover it.
    pub(crate) fn shown(&self, id: usize) -> bool {
        let node = &self.surface.nodes[id];
        let area = node.frame.intersect(node.clip);
        // A view fades all that is in it.
        let mut opacity = self.clock.opacity;
        let mut at = Some(id);
        while let Some(id) = at {
            opacity *= self.surface.nodes[id].style.opacity;
            at = self.surface.nodes[id].parent;
        }
        let ink = match node.widget {
            Widget::Text(_) => node.style.color,
            _ => Color::rgb(0, 0, 0),
        };
        area.w > 0.5 && area.h > 0.5 && ink.scale_alpha(opacity).a > 0
    }

    pub(crate) fn action_owner(&self, mut id: usize) -> Option<usize> {
        loop {
            let node = &self.surface.nodes[id];
            if matches!(node.widget, Widget::TextField { .. }) {
                return (!node.field_name.is_empty()).then_some(id);
            }
            if !node.command.is_empty() {
                return Some(id);
            }
            id = node.parent?;
        }
    }

    pub(crate) fn reachable(&self, id: usize) -> bool {
        let node = &self.surface.nodes[id];
        let (x, y) = node.frame.intersect(node.clip).center();
        let owner = self.action_owner(id);
        owner.is_some()
            && hit_test(&self.surface, x, y).and_then(|hit| self.action_owner(hit)) == owner
    }

    pub(crate) fn matches(&self, query: &Query, id: usize) -> bool {
        let node = &self.surface.nodes[id];
        if (!query.key.is_empty() && self.keys[id] != query.key)
            || (!query.test_id.is_empty() && node.test_id != query.test_id)
            || (!query.role.is_empty() && role_name(&node.widget) != query.role)
        {
            return false;
        }
        if query.label.is_empty() && query.contains.is_empty() {
            return query.is_set();
        }
        let label = node.a11y_label();
        (query.label.is_empty() || query.label == label) && label.contains(&query.contains)
    }

    pub(crate) fn unique(&self, query: &Query) -> Result<usize, (&'static str, &'static str)> {
        let mut matches = (0..self.surface.nodes.len()).filter(|&id| self.matches(query, id));
        let id = matches
            .next()
            .ok_or(("NOT_FOUND", "no element matched the query"))?;
        if matches.next().is_some() {
            return Err((
                "AMBIGUOUS_TARGET",
                "multiple targets matched, use the element key",
            ));
        }
        Ok(id)
    }
}

pub(crate) fn keys(surface: &surface_core::Surface, screen: &str) -> Vec<String> {
    use std::collections::BTreeMap;
    let mut counts = BTreeMap::new();
    for node in &surface.nodes {
        if !node.test_id.is_empty() {
            *counts.entry(&node.test_id).or_insert(0) += 1;
        }
    }
    let mut keys = vec![String::new(); surface.nodes.len()];
    let screen = screen.replace('~', "~0").replace('/', "~1");
    keys[surface.root] = format!("{screen}/root");
    for (id, node) in surface.nodes.iter().enumerate() {
        if counts.get(&node.test_id) == Some(&1) {
            let test_id = node.test_id.replace('~', "~0").replace('/', "~1");
            keys[id] = format!("{screen}/id/{test_id}");
        }
        for (index, &child) in node.children.iter().enumerate() {
            keys[child] = format!("{}/{index}", keys[id]);
        }
    }
    keys
}
