//! Pictures and videos kept on this computer, to be put in the gallery of any
//! number of phones. An agent names one that is kept here, never a file of the
//! computer.
use crate::{
    apps::{copy, Upload},
    server::{ok, ApiError, Response, Result},
    world::random_id,
};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use surface_android::{media, Phones};

pub const PATH: &str = "/v1/media";
/// Long enough for a video. It goes to the disk as it comes in, not to memory.
pub const MAX_MEDIA: usize = 1 << 30;

/// The files, in a folder of their own.
pub struct Media(PathBuf);

/// The name that a path sends a file under, or None for any other path.
pub fn sent(path: &str) -> Option<&str> {
    let name = path.strip_prefix(PATH)?.strip_prefix('/')?;
    (!name.contains('/')).then_some(name)
}

/// Only a name that means the same to a folder, a shell and a path of this server.
fn plain(name: &str) -> bool {
    let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    (1..=80).contains(&name.len()) && name.chars().all(fits) && !name.starts_with(['.', '-'])
}

impl Media {
    pub fn new(root: &Path) -> Self {
        Self(root.join("media"))
    }

    fn files(&self) -> impl Iterator<Item = fs::DirEntry> {
        fs::read_dir(&self.0).into_iter().flatten().flatten()
    }

    /// Uploads that were cut off when Surface ended.
    pub fn tidy(&self) {
        for entry in self.files() {
            if entry.path().extension().is_some_and(|kind| kind == "part") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    fn list(&self) -> Value {
        let mut all: Vec<_> = self
            .files()
            .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry)))
            .filter(|(name, _)| plain(name) && !name.ends_with(".part"))
            .filter_map(|(name, entry)| {
                Some(json!({"id": name, "bytes": entry.metadata().ok()?.len()}))
            })
            .collect();
        all.sort_by_key(|one| one["id"].to_string());
        json!({"media": all})
    }

    /// Keep a picture or a video. Its name gets the ending that fits what is in
    /// it, and it takes the place of one with the same name.
    pub fn save(&self, name: &str, body: &[u8], rest: impl Read, left: u64) -> Result<Value> {
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        if !plain(stem) || stem.len() > 70 {
            let why = "name it with up to 70 letters, digits, dots, dashes and underscores";
            return Err(ApiError::bad(why));
        }
        fs::create_dir_all(&self.0).map_err(ApiError::storage)?;
        let upload = Upload(self.0.join(format!("{}.part", random_id()?)));
        let mut file = File::create(&upload.0).map_err(ApiError::storage)?;
        file.write_all(body).map_err(ApiError::storage)?;
        copy(rest, &mut file, left)?;
        file.sync_all().map_err(ApiError::storage)?;
        drop(file);
        let kind = media::kind(&upload.0).map_err(ApiError::storage)?;
        let kind = kind.ok_or_else(|| {
            let why = "this is not a JPEG, PNG, GIF, WebP, HEIC, MP4, MOV or WebM file";
            ApiError(422, why.into())
        })?;
        let id = format!("{stem}.{kind}");
        fs::rename(&upload.0, self.0.join(&id)).map_err(ApiError::storage)?;
        Ok(json!({"id": id}))
    }

    fn find(&self, id: &str) -> Result<PathBuf> {
        let file = self.0.join(id);
        match plain(id) && !id.ends_with(".part") && file.is_file() {
            true => std::path::absolute(file).map_err(ApiError::storage),
            false => Err(ApiError::missing()),
        }
    }

    pub fn route(
        &self,
        phones: &Phones,
        method: &str,
        rest: &str,
        body: &[u8],
    ) -> Result<Response> {
        let parts: Vec<_> = rest.split('/').filter(|part| !part.is_empty()).collect();
        match (method, parts.as_slice()) {
            ("GET", []) => Ok(ok(self.list())),
            ("DELETE", [id]) => {
                fs::remove_file(self.find(id)?).map_err(ApiError::storage)?;
                Ok(ok(json!({"ok": true})))
            }
            ("POST", [id, "add"]) => {
                let file = self.find(id)?;
                let value: Value = serde_json::from_slice(body).map_err(ApiError::bad)?;
                let list = value["devices"].as_array().filter(|list| !list.is_empty());
                let serials = list.and_then(|all| all.iter().map(Value::as_str).collect());
                let mut serials: Vec<_> =
                    serials.ok_or_else(|| ApiError::bad("name the phones in `devices`"))?;
                serials.sort_unstable();
                serials.dedup();
                let out = phones.add_media(id, &file, &serials, &value);
                let good = out.iter().filter(|one| one["ok"] == true).count();
                Ok(ok(
                    json!({"ok": good == out.len(), "added": good, "phones": out}),
                ))
            }
            _ => Err(ApiError::missing()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_and_videos_are_kept_and_only_by_a_plain_name() {
        let root = std::env::temp_dir().join(format!("surface-media-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let media = Media::new(&root);
        let png = b"\x89PNG\r\n\x1a\n";
        let save =
            |name: &str, body: &[u8], rest: &[u8]| media.save(name, body, rest, rest.len() as u64);
        // It comes in two parts, and what is in it says what it is.
        assert_eq!(
            save("cat.jpg", &png[..3], &png[3..]).unwrap()["id"],
            "cat.png"
        );
        assert_eq!(fs::read(root.join("media/cat.png")).unwrap(), png);
        assert_eq!(save("cat.png", b"#!/bin/sh\n", b"").unwrap_err().0, 422);
        for name in ["../cat.png", "a b.png", ".png", "-r.png", "it's.png", ""] {
            assert_eq!(save(name, png, b"").unwrap_err().0, 400, "{name}");
        }
        assert_eq!(
            media.save("short.png", png, &b""[..], 9).unwrap_err().0,
            400
        );
        assert_eq!(
            media.list(),
            json!({"media": [{"id": "cat.png", "bytes": png.len()}]}),
            "nothing is left of those that were refused"
        );
        fs::write(root.join("secret.png"), png).unwrap();
        for id in ["../secret.png", "..", "dog.png"] {
            assert_eq!(media.find(id).unwrap_err().0, 404, "{id}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_is_sent_to_its_name() {
        assert_eq!(sent("/v1/media/cat.png"), Some("cat.png"));
        for path in ["/v1/media", "/v1/media/cat.png/add", "/v1/mediax/cat.png"] {
            assert_eq!(sent(path), None, "{path}");
        }
    }
}
