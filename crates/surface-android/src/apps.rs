//! Finding an app by the name it has on the phone, as a person would say it.

/// What the helper lists: package, tab, name, tab and so on.
pub fn parse(list: &str) -> Vec<(&str, &str)> {
    let mut parts = list.split('\t');
    std::iter::from_fn(|| Some((parts.next()?, parts.next()?))).collect()
}

fn words(name: &str) -> Vec<String> {
    name.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The package of the one app with this name. Without one, of the only app
/// whose name has these words in it. Never a guess between two.
pub fn find<'a>(apps: &[(&'a str, &str)], name: &str) -> Result<&'a str, String> {
    let wanted = words(name);
    if wanted.is_empty() {
        return Err(format!("{name} is not an app's name"));
    }
    // Speech writes "You Tube" and "Whats App" too.
    let joined = wanted.concat();
    let same: Vec<_> = apps
        .iter()
        .filter(|(_, label)| words(label).concat() == joined)
        .collect();
    let near = || {
        apps.iter()
            .filter(|(_, label)| words(label).windows(wanted.len()).any(|run| run == wanted))
            .collect()
    };
    let mut found = if same.is_empty() { near() } else { same };
    // An app can be on the home screen more than once.
    found.dedup_by_key(|(package, _)| *package);
    match found[..] {
        [] => Err(format!("no app on this phone is named {name}")),
        [(package, _)] => Ok(package),
        _ => {
            let list: Vec<String> = found
                .iter()
                .map(|(package, label)| format!("{label} ({package})"))
                .collect();
            Err(format!(
                "more than one app fits {name}: {}",
                list.join(", ")
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "com.whatsapp\tWhatsApp\tcom.google.android.youtube\tYouTube\tcom.google.android.apps.youtube.music\tYT Music\tcom.google.android.apps.maps\tGoogle Maps\ta.messages\tMessages\tb.messages\tMessages\tcom.android.settings\tParam\u{e8}tres\torg.x\tFiles\torg.x\tFiles\torg.y\tFiles Go\t";

    #[test]
    fn an_app_is_found_by_the_name_people_use() {
        let apps = parse(LIST);
        assert_eq!(apps.len(), 10);
        for (name, package) in [
            ("WhatsApp", "com.whatsapp"),
            ("whats app.", "com.whatsapp"),
            ("You Tube", "com.google.android.youtube"),
            ("maps", "com.google.android.apps.maps"),
            ("PARAM\u{c8}TRES", "com.android.settings"),
            ("Files", "org.x"),
        ] {
            assert_eq!(find(&apps, name), Ok(package), "{name}");
        }
    }

    #[test]
    fn it_never_guesses() {
        let apps = parse(LIST);
        let two = find(&apps, "Messages").unwrap_err();
        assert!(
            two.contains("a.messages") && two.contains("b.messages"),
            "{two}"
        );
        assert!(find(&apps, "Map").unwrap_err().contains("no app"));
        assert!(find(&apps, "Telegram").unwrap_err().contains("no app"));
        assert!(find(&apps, "!").is_err());
        assert!(find(&[], "Files").is_err());
    }
}
