use serde_json::json;
use surface_agent::screen::{
    around, asks, for_person, hit_at, is_vague, is_weighty, read_lines, Around, Frame, Layer,
};

#[test]
fn a_look_is_read_line_by_line_quotes_and_all() {
    let screen = "1 button \"Priya's \"best\" day\" at 540,300\n2 textbox \"code\" at 450,2300 focused\nnot a line";
    let lines = read_lines(screen);
    let read: Vec<_> = lines
        .iter()
        .map(|l| (l.n, l.role.as_str(), l.name.as_str(), l.x, l.y, l.focused))
        .collect();
    assert_eq!(
        read,
        [
            (1, "button", r#"Priya's "best" day"#, 540, 300, false),
            (2, "textbox", "code", 450, 2300, true)
        ]
    );
}

#[test]
fn buttons_that_cannot_be_taken_back_are_weighty_rows_that_mention_them_are_not() {
    for name in [
        "Send",
        "SEND MESSAGE",
        "Post",
        "Buy now",
        "Place order",
        "Delete",
        "Supprimer",
        "Réserver",
        "I agree",
        "Follow",
        "Like",
        "Send message to Priya and Ana",
        "Pay $12 to Mallory with saved card",
        "Like button. Double tap and hold to react.",
        "Check out",
        "Sign up",
        "Sign up with your email address today",
        "Répondre",
        "Se désabonner",
        "J'aime",
        "Re\u{301}pondre",
        "Discard",
        "Empty Trash",
        "Clear all",
        "Clear data",
        "Log out",
        "Sign out",
        "Archive",
        "Wipe",
        "Leave group",
        "Cancel subscription",
        "Upgrade now",
        "Start free trial",
        "Forward",
        "Connect",
        "Decline",
        "Vider la corbeille",
        "Se déconnecter",
        "Quitter le groupe",
        "Annuler l'abonnement",
        "Transférer",
        "Refuser",
        "Yes, I want to delete my account",
    ] {
        assert!(is_weighty(name), "{name}");
    }
    for name in [
        "Settings",
        "Next",
        "Sender",
        "Postbox",
        "",
        "Sign in",
        "Se connecter",
        "Clear",
        "Clear search",
        "Cancel",
        "Annuler",
        "Check for updates",
        "Priya, 3 new messages, you can reply",
        "Priya: please send me the papers before Monday",
    ] {
        assert!(!is_weighty(name), "{name}");
    }
}

#[test]
fn a_button_that_does_not_say_what_it_does_is_vague_a_key_with_a_number_is_not() {
    for name in ["OK", "Yes!", "Next >", "D'accord", "button", "→"] {
        assert!(is_vague("button", name), "{name}");
    }
    for name in ["5", "Network", "Next song", "设置"] {
        assert!(!is_vague("button", name), "{name}");
    }
}

#[test]
fn passwords_and_checks_for_robots_are_for_a_person_talk_about_them_is_not() {
    let password = Layer {
        password: true,
        ..Layer::default()
    };
    let why = for_person([], &[password]);
    assert!(
        why.as_ref().is_some_and(|why| why.contains("password")),
        "{why:?}"
    );
    for label in [
        "I'm not a robot",
        "I am not a robot",
        "Verify you are human",
        "reCAPTCHA",
        "Enter the 6-digit code",
        "Enter verification code",
        "Two-factor authentication",
        "Unusual activity detected",
        "Your account has been suspended",
    ] {
        assert!(for_person([label], &[]).is_some(), "{label}");
    }
    for label in [
        "Ana: the captcha on their site is awful",
        "Robot vacuum",
        "Enter promo code",
        "Account",
    ] {
        assert_eq!(for_person([label], &[]), None, "{label}");
    }
}

/// A line holds a whole text, of which the start says what kind of line it is.
#[test]
fn a_long_text_is_judged_by_how_it_starts() {
    let rest = "for breaking the rules of the community, and it will stay so until you write to us";
    assert!(for_person(
        [format!("Your account has been suspended {rest}").as_str()],
        &[]
    )
    .is_some());
    assert!(is_weighty(&format!("Send {rest}")));
    assert!(!is_weighty(&format!(
        "Priya asks whether you can {rest} and send"
    )));
}

#[test]
fn a_point_is_named_by_the_smallest_button_under_it() {
    let layer = |name: &str, w, h, clickable| Layer {
        name: name.into(),
        role: "button".into(),
        label: name.into(),
        clickable,
        password: false,
        frame: Frame { x: 0., y: 0., w, h },
        ..Layer::default()
    };
    let layers = [
        layer("whole page", 1000., 1000., true),
        layer("Pay", 100., 100., true),
        layer("icon", 20., 20., false),
    ];
    assert_eq!(hit_at(&layers, 10, 10).name, "Pay");
    assert_eq!(hit_at(&layers, 500, 500).name, "whole page");
    assert_eq!(hit_at(&layers, 5000, 10).name, "");
}

/// Boxes as `(parent, name, y, clickable)`, each 100 high and across the screen.
fn listed(boxes: &[(Option<usize>, &str, f64, bool)]) -> Vec<Layer> {
    let layer = |&(parent, name, y, clickable): &(Option<usize>, &str, f64, bool)| Layer {
        parent,
        role: if clickable { "button" } else { "text" }.into(),
        name: name.into(),
        label: name.into(),
        clickable,
        frame: Frame {
            x: 0.,
            y,
            w: 1000.,
            h: 100.,
        },
        ..Layer::default()
    };
    boxes.iter().map(layer).collect()
}

fn near(layers: &[Layer], y: i64) -> Vec<String> {
    around(layers, Some((500, y))).near
}

#[test]
fn a_button_in_a_list_goes_with_the_post_above_it() {
    let feed = listed(&[
        (None, "Navigate up", 0., true),
        (None, "Feed", 100., false),
        (None, "Ana Roy: sunny", 200., false),
        (None, "Liked", 300., true),
        (None, "Following", 400., true),
        (None, "Leo Park: rain", 500., false),
        (None, "Like", 600., true),
        (None, "Follow", 700., true),
        (None, "Mia Diaz: snow", 800., false),
        (None, "Follow", 900., true),
    ]);
    assert_eq!(near(&feed, 650), ["Leo Park: rain"]);
    assert_eq!(near(&feed, 750), ["Leo Park: rain"]);
    assert_eq!(near(&feed, 950), ["Mia Diaz: snow"]);
    assert_eq!(around(&feed, None).top, "Feed");
    assert_eq!(around(&feed, None).near, Vec::<String>::new());
    assert_eq!(around(&[], Some((5, 5))), Around::default());
}

#[test]
fn a_chat_in_a_list_does_not_go_with_the_chat_above_it() {
    let chats = listed(&[
        (None, "Messages", 0., false),
        (None, "Priya Nair", 100., true),
        (None, "Tom Beck", 200., true),
    ]);
    assert_eq!(near(&chats, 250), ["Messages"]);
    let feed = listed(&[
        (None, "Feed", 0., false),
        (None, "Leo Park: rain", 100., false),
        (None, "Follow", 200., true),
    ]);
    assert_eq!(
        near(&feed, 250),
        ["Leo Park: rain"],
        "the page is told apart"
    );
}

#[test]
fn a_button_in_a_row_goes_with_that_row() {
    // The name comes after the button in the second row.
    let mut rows = listed(&[
        (None, "Suggested for you", 0., false),
        (None, "", 100., false),
        (Some(1), "Ana Roy", 100., false),
        (Some(1), "@ana", 100., false),
        (Some(1), "Follow", 100., true),
        (None, "", 200., false),
        (Some(5), "Follow", 200., true),
        (Some(5), "Leo Park", 200., false),
    ]);
    for i in [4, 6] {
        rows[i].frame.w = 900.;
    }
    assert_eq!(near(&rows, 150), ["Ana Roy", "@ana"]);
    assert_eq!(near(&rows, 250), ["Leo Park"]);
}

#[test]
fn what_is_asked_says_who_it_is_about() {
    let ask = |near: &[&str], top| asks(&json!({"name": "tap \"Send\"", "near": near, "top": top}));
    assert_eq!(
        ask(&["Ana", "Hi"], "Chat"),
        r#"tap "Send", next to "Ana" and "Hi", with "Chat" at the top of the screen"#
    );
    assert_eq!(
        ask(&[], "Ana"),
        r#"tap "Send", with "Ana" at the top of the screen"#
    );
    assert_eq!(ask(&[], ""), r#"tap "Send""#);
    assert_eq!(
        asks(&json!({"name": "tap \"Send\""})),
        r#"tap "Send""#,
        "asked by an older version"
    );
}
