use surface_agent::screen::{for_person, hit_at, is_vague, is_weighty, read_lines, Frame, Layer};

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
