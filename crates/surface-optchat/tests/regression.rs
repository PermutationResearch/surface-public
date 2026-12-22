use serde_json::json;
use surface_optchat::{invoke, run_subagent, Chat, Facts};
use surface_runtime::{condo_app, Session};

#[test]
fn an_oracle_is_required() {
    let mut session = Session::open(condo_app(), "narrow").unwrap();
    let result = invoke(&mut session, "surface.diff", &json!({}));
    assert_eq!(result["ok"], false);
}

#[test]
fn chat_respects_byte_budget_even_for_long_multibyte_messages() {
    let mut chat = Chat::new("test", 4);
    chat.append("agent", "🌊".repeat(200), Facts::empty())
        .unwrap();
    assert!(chat.log.view_text(80).len() <= 80);
}

#[test]
fn failure_has_a_failure_message() {
    let mut session = Session::open(condo_app(), "phone").unwrap();
    let mut chat = Chat::new("test", 8);
    assert!(run_subagent(&mut chat, &mut session, "ticket").unwrap().ok);
    assert!(!run_subagent(&mut chat, &mut session, "ticket").unwrap().ok);
    assert!(chat.view().items.last().unwrap().text.contains("failed"));
}

#[test]
fn tool_name_cannot_be_overridden() {
    let mut session = Session::open(condo_app(), "phone").unwrap();
    let result = invoke(
        &mut session,
        "surface.assert",
        &json!({"type":"memory","key":"unexpected","value":1}),
    );
    assert_eq!(result["ok"], false);
    assert!(!session.memory.contains_key("unexpected"));
}

#[test]
fn screenshot_can_be_checked_with_real_pixel_tolerance() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut session = Session::open(condo_app(), "narrow").unwrap();
    let shot = invoke(&mut session, "surface.screenshot", &json!({}));
    let png = STANDARD
        .decode(shot["png_base64"].as_str().unwrap())
        .unwrap();
    let mut oracle = surface_core::decode_png(&png).unwrap();
    oracle.pixels[0] ^= 1;
    let mut input = json!({"oracle_png":STANDARD.encode(surface_core::encode_png(&oracle))});
    let different = invoke(&mut session, "surface.diff", &input);
    assert_eq!(different["different"], 1);
    assert_eq!(different["ok"], false);
    input["tolerance"] = json!(1);
    assert_eq!(invoke(&mut session, "surface.diff", &input)["ok"], true);
    input["tolerance"] = json!(256);
    assert_eq!(
        invoke(&mut session, "surface.diff", &input)["code"],
        "INVALID_TOLERANCE"
    );
}

#[test]
fn binary_output_does_not_enter_chat_history() {
    let mut chat = Chat::new("test", 4);
    chat.note_tool(
        "surface.screenshot",
        &json!({}),
        &json!({"ok":true,"png_base64":"sensitive-pixels"}),
    )
    .unwrap();
    assert!(!chat
        .log
        .try_zoom(1, 1)
        .unwrap()
        .contains("sensitive-pixels"));
}

#[test]
fn history_recovers_zoom_and_summary_without_rewriting_messages() {
    let path = std::env::temp_dir().join(format!("surface-replay-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let mut chat = Chat::new("test", 1);
    chat.attach_log_dir(&path).unwrap();
    let body = format!("{}🌊\n{}", "a".repeat(511), "z".repeat(1024));
    let mut facts = Facts::empty();
    facts.nav = "desk".into();
    chat.append("agent", &body, facts).unwrap();
    chat.append("tool", "after", Facts::empty()).unwrap();
    let mut recovered = Chat::new("test", 1);
    recovered.attach_log_dir(&path).unwrap();
    assert_eq!(recovered.len(), 2);
    assert!(recovered.view().items[0].text.contains("nav=desk"));
    assert_eq!(recovered.log.try_zoom(0, 1).unwrap(), body);
    assert_eq!(recovered.append("user", "new", Facts::empty()).unwrap(), 2);
    let mut after = Chat::new("test", 1);
    after.attach_log_dir(&path).unwrap();
    assert_eq!(after.len(), 3);
    assert_eq!(after.log.try_zoom(2, 1).unwrap(), "new");
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_record_that_was_cut_off_does_not_lose_the_chat() {
    let dir = std::env::temp_dir().join(format!("surface-chat-torn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let open = || {
        let mut chat = Chat::new("test", 4);
        chat.attach_log_dir(&dir).map(|()| chat)
    };
    std::fs::create_dir(&dir).unwrap();
    let mut chat = open().unwrap();
    for text in ["one", "two \u{e9}"] {
        chat.append("agent", text, Facts::excerpt(text)).unwrap();
    }
    drop(chat);
    let file = std::fs::read_dir(dir.join("main")).unwrap().next();
    let file = file.unwrap().unwrap().path();
    let whole = std::fs::read(&file).unwrap();
    let first = whole.iter().position(|b| *b == b'\n').unwrap() + 1;
    // Also in the middle of a letter, and right before the end of the line.
    let letter = whole.iter().rposition(|b| *b == 0xa9).unwrap();
    for (end, kept) in [(first + 1, 1), (letter, 1), (whole.len() - 1, 2)] {
        std::fs::write(&file, &whole[..end]).unwrap();
        let mut chat = open().unwrap_or_else(|why| panic!("cut at {end}: {why}"));
        assert_eq!(chat.len(), kept, "cut at {end}");
        chat.append("agent", "after", Facts::empty()).unwrap();
        drop(chat);
        assert_eq!(open().unwrap().len(), kept + 1, "cut at {end}");
    }
    // One in the middle is not something that a stop explains.
    let mut broken = whole.clone();
    broken[first - 2] = b'x';
    std::fs::write(&file, &broken).unwrap();
    assert!(open().is_err());
    assert_eq!(std::fs::read(&file).unwrap(), broken, "it is left alone");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn failed_write_is_reported_without_adding_a_message() {
    let path = std::env::temp_dir().join(format!("surface-io-failure-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let mut chat = Chat::new("test", 1);
    chat.attach_log_dir(&path).unwrap();
    std::fs::remove_dir(path.join("main")).unwrap();
    assert!(chat.append("user", "missing", Facts::empty()).is_err());
    assert!(chat.is_empty());
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn both_views_cover_ten_thousand_messages_and_stay_interactive() {
    let mut chat = Chat::new("test", 8);
    let text = "a".repeat(80);
    for _ in 0..10_000 {
        chat.append("agent", &text, Facts::empty()).unwrap();
    }
    let start = std::time::Instant::now();
    let view = chat.view();
    let log = chat.log.view_text(65536);
    let elapsed = start.elapsed();
    eprintln!("10,000-message structured and raw views took {elapsed:?}");
    assert!(
        elapsed < std::time::Duration::from_millis(700),
        "views exceeded refresh interval: {elapsed:?}"
    );
    assert!(view.items.len() <= 8);
    assert_eq!(view.items.len(), log.lines().count() - 2);
    let mut end = 0;
    for (item, line) in view.items.iter().zip(log.lines().skip(1)) {
        assert_eq!(item.lo, end);
        assert!(line.starts_with(&format!("{}+{}|", item.lo, item.hi - item.lo)));
        assert!(chat.log.try_zoom(item.lo, item.hi - item.lo).is_ok());
        end = item.hi;
    }
    assert_eq!(end, 10_000);
    assert!(chat.log.try_zoom(usize::MAX, 1).is_err());
    assert!(chat.log.try_zoom(0, usize::MAX).is_err());
}

#[test]
fn budget_of_one_can_zoom_and_return_to_live_history() {
    let mut chat = Chat::new("test", 1);
    for row in 0..7 {
        chat.append("user", row.to_string(), Facts::empty())
            .unwrap();
    }
    chat.zoom_in(0, 7);
    assert_eq!(chat.view().focus_hi, 4);
    chat.zoom_out();
    chat.append("user", "new", Facts::empty()).unwrap();
    assert_eq!(chat.view().focus_hi, 8);
}
