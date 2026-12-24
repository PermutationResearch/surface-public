//! Pictures and videos put on a phone, where its gallery and every app that
//! picks one can find them.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::adb::quote;

/// The folder on an Android phone. The gallery shows it as an album.
const FOLDER: &str = "/storage/emulated/0/DCIM/Surface";

/// How the name of such a file ends, going by what is in it, not by its name.
pub fn kind(file: &Path) -> Result<Option<&'static str>, String> {
    let mut head = Vec::new();
    File::open(file)
        .and_then(|file| file.take(12).read_to_end(&mut head))
        .map_err(|err| err.to_string())?;
    Ok(kind_of(&head))
}

fn kind_of(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\xff\xd8\xff") {
        return Some("jpg");
    }
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("png");
    }
    if head.starts_with(b"GIF8") {
        return Some("gif");
    }
    if head.starts_with(b"\x1a\x45\xdf\xa3") {
        return Some("webm");
    }
    if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        return Some("webp");
    }
    if head.get(4..8) != Some(b"ftyp") {
        return None;
    }
    match head.get(8..12)? {
        b"heic" | b"heix" | b"mif1" | b"msf1" => Some("heic"),
        b"qt  " => Some("mov"),
        b"isom" | b"iso2" | b"iso4" | b"iso5" | b"iso6" | b"mp41" | b"mp42" | b"avc1" | b"M4V "
        | b"MSNV" | b"dash" => Some("mp4"),
        _ => None,
    }
}

/// Where a file of this name goes on an Android phone.
pub(crate) fn place(name: &str) -> String {
    format!("{FOLDER}/{name}")
}

/// The line that has Android list a file that was put there, and that prints
/// `listed` once it does. Until then it is pending, and no app is shown it. The
/// broadcast is the quick way, and not every Android still listens to it.
pub(crate) fn list(place: &str) -> String {
    let file = quote(place);
    let url = quote(&format!("file://{place}"));
    // One quoted value within another: the name itself holds no quotes.
    let query = quote(&format!("_data='{place}' AND is_pending=0"));
    format!(
        "am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d {url} >/dev/null 2>&1; \
         for n in 1 2 3 4 5 6 7 8; do \
         case \"$(content query --uri content://media/external/file --projection _id --where {query} 2>/dev/null)\" in *_id=*) echo listed; break;; esac; \
         [ $n = 4 ] && content call --uri content://media --method scan_file --arg {file} >/dev/null 2>&1; \
         sleep 1; done"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_what_is_in_it() {
        for (head, kind) in [
            (&b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01"[..], Some("jpg")),
            (b"\x89PNG\r\n\x1a\n\0\0\0\r", Some("png")),
            (b"RIFF\x10\0\0\0WEBP", Some("webp")),
            (b"RIFF\x10\0\0\0WAVE", None),
            (b"\0\0\0\x18ftypmp42", Some("mp4")),
            (b"\0\0\0\x14ftypqt  ", Some("mov")),
            (b"\0\0\0\x18ftypheic", Some("heic")),
            (b"\0\0\0\x18ftypcrx ", None),
            (b"PK\x03\x04", None),
            (b"", None),
        ] {
            assert_eq!(kind_of(head), kind, "{head:?}");
        }
    }
}
