//! What Android will call the app in an APK. Only the parts that say so are read,
//! as an APK can be larger than there is memory to spare.
use flate2::read::DeflateDecoder;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

const MANIFEST: &[u8] = b"AndroidManifest.xml";
/// The end record and the longest comment that can follow it.
const END: u64 = 22 + 0xffff;
const MAX_LIST: u64 = 64 << 20;
const MAX_MANIFEST: u64 = 8 << 20;

const NOT_AN_APK: &str =
    "this is not an APK or IPA. A bundle (.aab, .apks or .xapk) has to be made into one APK first";
pub(crate) const DAMAGED: &str = "the app's file is damaged";

/// The app's id, such as `org.example.app`.
pub fn app_id(file: &Path) -> Result<String, String> {
    let manifest = member(file, |name| name == MANIFEST)?.ok_or(NOT_AN_APK)?;
    let (id, split) = about(&manifest).ok_or(DAMAGED)?;
    if split {
        return Err("this is one part of an app that comes in several, choose its full APK".into());
    }
    let fine = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let words = id
        .split('.')
        .all(|word| !word.is_empty() && word.chars().all(fine));
    match words && id.contains('.') && id.len() < 200 {
        true => Ok(id),
        false => Err(DAMAGED.into()),
    }
}

fn number(bytes: &[u8], at: usize, size: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(size)?)?;
    Some(
        bytes
            .iter()
            .rev()
            .fold(0, |all, byte| all << 8 | usize::from(*byte)),
    )
}

fn part(file: &mut File, at: u64, size: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let read = file.seek(SeekFrom::Start(at));
    let read = read.and_then(|_| file.take(size).read_to_end(&mut bytes));
    match read {
        Ok(got) if got as u64 == size => Ok(bytes),
        _ => Err(DAMAGED.into()),
    }
}

/// The first file in the archive with a name like that. None also when this is
/// no archive.
pub(crate) fn member(
    file: &Path,
    wanted: impl Fn(&[u8]) -> bool,
) -> Result<Option<Vec<u8>>, String> {
    let file = &mut File::open(file).map_err(|err| format!("the app cannot be read: {err}"))?;
    let size = file.metadata().map_err(|err| err.to_string())?.len();
    let tail = part(file, size.saturating_sub(END), size.min(END))?;
    let end = tail.windows(4).rposition(|four| four == b"PK\x05\x06");
    let Some(end) = end else {
        return Ok(None);
    };
    let end = &tail[end..];
    let (length, from) = (number(end, 12, 4), number(end, 16, 4));
    let (length, from) = length.zip(from).ok_or(DAMAGED)?;
    if length as u64 > MAX_LIST {
        return Err(DAMAGED.into());
    }
    let list = part(file, from as u64, length as u64)?;
    let mut at = 0;
    while list.get(at..at + 4) == Some(b"PK\x01\x02") {
        let field = |offset, size| number(&list, at + offset, size).ok_or(DAMAGED);
        let (name, extra, comment) = (field(28, 2)?, field(30, 2)?, field(32, 2)?);
        if list.get(at + 46..at + 46 + name).is_some_and(&wanted) {
            let (method, packed, header) = (field(10, 2)?, field(20, 4)?, field(42, 4)? as u64);
            let head = part(file, header, 30)?;
            let skip = number(&head, 26, 2).zip(number(&head, 28, 2));
            let skip = skip.map(|(name, extra)| 30 + name + extra).ok_or(DAMAGED)?;
            if packed as u64 > MAX_MANIFEST {
                return Err(DAMAGED.into());
            }
            let packed = part(file, header + skip as u64, packed as u64)?;
            if method == 0 {
                return Ok(Some(packed));
            }
            let mut out = Vec::new();
            let read = DeflateDecoder::new(&packed[..])
                .take(MAX_MANIFEST)
                .read_to_end(&mut out);
            return read.map(|_| Some(out)).map_err(|_| DAMAGED.into());
        }
        at += 46 + name + extra + comment;
    }
    Ok(None)
}

/// The `package` of a compiled manifest, and whether it is that of a split.
fn about(xml: &[u8]) -> Option<(String, bool)> {
    const STRINGS: usize = 1;
    const ELEMENT: usize = 0x102;
    let (mut at, mut texts) = (8, 0);
    loop {
        let (kind, size) = (number(xml, at, 2)?, number(xml, at + 4, 4)?);
        match kind {
            STRINGS => texts = at,
            // The first one is <manifest>.
            ELEMENT => break,
            _ => {}
        }
        at = at.checked_add(size.max(8))?;
    }
    let text = |index| string(xml, texts, index);
    let first = at + 16 + number(xml, at + 24, 2)?;
    let (size, count) = (number(xml, at + 26, 2)?, number(xml, at + 28, 2)?);
    let (mut id, mut split) = (None, false);
    for n in 0..count {
        let attribute = first + n * size;
        match text(number(xml, attribute + 4, 4)?)?.as_str() {
            "package" => id = text(number(xml, attribute + 8, 4)?),
            "split" => split = true,
            _ => {}
        }
    }
    Some((id?, split))
}

fn string(xml: &[u8], pool: usize, index: usize) -> Option<String> {
    if index >= number(xml, pool + 8, 4)? {
        return None;
    }
    let head = pool + number(xml, pool + 2, 2)?;
    let start = pool + number(xml, pool + 20, 4)? + number(xml, head + index * 4, 4)?;
    if number(xml, pool + 16, 4)? & 0x100 != 0 {
        // UTF-8, after its length in characters and in bytes, of one or two bytes each.
        let wide = |at| Some(1 + usize::from(number(xml, at, 1)? & 0x80 != 0));
        let length = start + wide(start)?;
        let mut size = number(xml, length, 1)?;
        if size & 0x80 != 0 {
            size = (size & 0x7f) << 8 | number(xml, length + 1, 1)?;
        }
        let from = length + wide(length)?;
        return String::from_utf8(xml.get(from..from + size)?.to_vec()).ok();
    }
    let size = number(xml, start, 2)?;
    let bytes = xml.get(start + 2..start + 2 + size * 2)?;
    let units = bytes
        .chunks(2)
        .map(|two| u16::from_le_bytes([two[0], two[1]]));
    char::decode_utf16(units).collect::<Result<_, _>>().ok()
}

/// Android's reason for refusing an app, in words that say what to do.
pub(crate) fn refusal(detail: &str) -> String {
    let known = [
        ("NO_MATCHING_ABIS", "this app is not made for this phone's processor. An emulator on a Mac needs an arm64 build"),
        ("UPDATE_INCOMPATIBLE", "the phone has this app signed by somebody else. Remove that one first, which deletes its data"),
        ("VERSION_DOWNGRADE", "the phone has a newer version of this app. Remove that one first, which deletes its data"),
        ("INSUFFICIENT_STORAGE", "the phone has too little space left"),
        ("OLDER_SDK", "this app needs a newer Android than this phone has"),
        ("DEPRECATED_SDK", "this app is made for an Android too old for this phone"),
        ("MISSING_SPLIT", "this is only a part of the app, choose its full APK"),
        ("NO_CERTIFICATES", "this APK is not signed"),
        ("USER_RESTRICTED", "the phone does not allow it. Allow installing over USB in its developer options"),
    ];
    let found = known.iter().find(|(code, _)| detail.contains(code));
    found.map_or_else(|| detail.to_owned(), |(_, words)| (*words).into())
}
