//! What an iPhone will call the app in an IPA, and which iOS it needs.
use crate::apk::{member, DAMAGED};
use std::{io::Cursor, path::Path};

pub struct About {
    /// The app's id, such as `org.example.app`.
    pub id: String,
    /// The oldest iOS it runs on, or nothing when it does not say.
    pub needs: String,
}

/// Whether this is an IPA at all.
pub fn is_ipa(file: &Path) -> Result<bool, String> {
    Ok(member(file, is_info)?.is_some())
}

pub fn about(file: &Path) -> Result<About, String> {
    let info = member(file, is_info)?.ok_or("this is not an IPA")?;
    let info = plist::Value::from_reader(Cursor::new(info)).map_err(|_| DAMAGED)?;
    let info = info.as_dictionary().ok_or(DAMAGED)?;
    let text = |key| info.get(key).and_then(plist::Value::as_string);
    let id = text("CFBundleIdentifier").unwrap_or_default();
    // It becomes the name of a file.
    let fine = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let words = id
        .split('.')
        .all(|word| !word.is_empty() && word.chars().all(fine));
    if !words || !id.contains('.') || id.len() >= 200 {
        return Err(DAMAGED.into());
    }
    let needs = text("MinimumOSVersion").unwrap_or_default().into();
    Ok(About {
        id: id.into(),
        needs,
    })
}

/// `Payload/Some.app/Info.plist`, and none of the ones deeper inside.
fn is_info(name: &[u8]) -> bool {
    let inside = name.strip_prefix(b"Payload/");
    let app = inside.and_then(|rest| rest.strip_suffix(b".app/Info.plist"));
    app.is_some_and(|app| !app.is_empty() && !app.contains(&b'/'))
}
