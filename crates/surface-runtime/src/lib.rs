//! Local simulator host.
//!
//! A session is a process-owned UI: the element tree for the current screen,
//! navigation, storage, and the frame clock. It does not keep the agent
//! conversation. That log lives in `surface-optchat`, which calls this crate
//! as a tool.

pub mod build;
mod compose;
mod history;
mod images;
pub mod keyboard;
mod observation;
mod recording;
pub mod session;
pub mod spec;
pub mod syntax;

pub use session::{report_json, ActionReport, Session};
pub use spec::{condo_app, condo_script, device, load_app_json, load_source, AppSpec, Device};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn condo_flow_checks_a_ticket_and_submits_the_form() {
        let mut session = Session::open(condo_app(), "phone").unwrap();
        let report = session.run_script(&condo_script());
        assert!(report.ok, "{}", report.detail);
        assert_eq!(report.nav.last().map(String::as_str), Some("chat"));
        let submissions = session
            .storage
            .get("submissions")
            .and_then(|v| v.as_array())
            .unwrap();
        assert_eq!(submissions.len(), 1);
        assert!(session.memory.get("lastTicket").is_some());
        assert!(session.missing.is_empty());
    }

    #[test]
    fn empty_summary_stays_on_the_form() {
        let mut session = Session::open(condo_app(), "phone").unwrap();
        session.act_json(&json!({"type": "open", "url": "condo://form"}), true);
        session.act_json(
            &json!({"type": "type", "query": {"testID": "field-unit"}, "text": "12"}),
            true,
        );
        let report = session.act_json(&json!({"type": "tap", "query": {"testID": "submit"}}), true);
        assert!(!report.ok);
        assert_eq!(session.nav_names().last().map(String::as_str), Some("form"));
    }

    #[test]
    fn stylesheet_row_lays_out_side_by_side_and_paints_the_resting_pressable() {
        let app = load_source("Row.jsx", include_str!("../../../examples/condo/Row.jsx")).unwrap();
        let session = Session::open(app, "phone").unwrap();
        let tree = session.tree();
        let a = find_id(&tree, "a").expect("label a");
        let b = find_id(&tree, "b").expect("label b");
        assert!(a.frame.x + a.frame.w <= b.frame.x + 1.0);
        assert!((a.frame.y - b.frame.y).abs() < 2.0);
        let go = find_id(&tree, "go").expect("pressable");
        let shot = session.screenshot();
        let px = shot
            .pixel((go.frame.x + 6.0) as i32, (go.frame.y + 6.0) as i32)
            .unwrap();
        assert_eq!((px.r, px.g, px.b), (0xc4, 0x5c, 0x26));
        assert!(session.missing.iter().any(|api| api == "MapView"));
    }

    #[test]
    fn map_view_is_logged_as_a_missing_api() {
        let app = load_source("Row.jsx", r#"<View><MapView testID="map" /></View>"#).unwrap();
        let session = Session::open(app, "phone").unwrap();
        assert_eq!(session.missing, vec!["MapView".to_string()]);
        assert!(session
            .tree()
            .children
            .iter()
            .any(|node| node.role == "view"));
    }

    #[test]
    fn kotlin_source_opens_as_a_screen_and_names_what_it_lacks() {
        let source = "fun Home() { Column { Text(\"Hi\") ; Map() } }";
        let session = Session::open(load_source("Home.kt", source).unwrap(), "phone").unwrap();
        assert_eq!(session.missing, ["Map"]);
        let shown = session.surface.nodes.iter().any(|node| node.label == "Hi");
        assert!(shown);
    }

    #[test]
    fn recording_restores_the_submitted_request() {
        let mut session = Session::open(condo_app(), "phone").unwrap();
        assert!(session.run_script(&condo_script()).ok);
        let saved = session.recording();
        let restored = Session::resume(condo_app(), &saved).unwrap();
        assert_eq!(restored.nav_names(), session.nav_names());
        assert_eq!(restored.storage.get("last"), session.storage.get("last"));
    }

    fn find_id<'a>(
        node: &'a surface_core::A11yNode,
        test_id: &str,
    ) -> Option<&'a surface_core::A11yNode> {
        if node.test_id == test_id {
            return Some(node);
        }
        node.children
            .iter()
            .find_map(|child| find_id(child, test_id))
    }

    #[test]
    fn two_sessions_do_not_share_storage() {
        let mut first = Session::open(condo_app(), "phone").unwrap();
        let second = Session::open(condo_app(), "narrow").unwrap();
        first.act_json(
            &json!({"type": "memory", "key": "note", "value": "one"}),
            true,
        );
        assert!(second.memory.get("note").is_none());
        assert_eq!(second.device.width, 320.0);
    }
}
