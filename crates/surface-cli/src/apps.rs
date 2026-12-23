//! Apps for Android phones and iPhones kept on this computer, to be put on any number of phones: those
//! that somebody sent, and published ones to try things with, which
//! `scripts/fetch-native-releases.py` downloads.
use crate::{
    server::{ok, ApiError, Response, Result},
    world::random_id,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};
use surface_android::{apk, ipa, Phones};

pub const PATH: &str = "/v1/android-apps";
/// Large enough for a game. It goes to the disk as it comes in, not to memory.
pub const MAX_APP: usize = 1 << 30;
/// How the file of an app ends, and what it runs on.
type Kind = (&'static str, &'static str);
const APK: Kind = ("apk", "android");
const IPA: Kind = ("ipa", "ios");
const PLATFORMS: [Kind; 2] = [APK, IPA];
const PUBLISHED: &str = "var/native-releases";

#[derive(Deserialize)]
struct Release {
    name: String,
    file: String,
    sha256: String,
}

/// The apps, in a folder of their own.
pub struct Apps {
    folder: PathBuf,
    published: PathBuf,
}

/// Removes an upload that did not become an app.
struct Upload(PathBuf);
impl Drop for Upload {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn releases() -> BTreeMap<String, Release> {
    let list = include_str!("../../../surface_app/releases.json");
    serde_json::from_str(list).expect("the list of releases is readable")
}

impl Apps {
    pub fn new(root: &Path) -> Self {
        Self {
            folder: root.join("apps"),
            published: PUBLISHED.into(),
        }
    }

    /// Uploads that were cut off when Surface ended.
    pub fn tidy(&self) {
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            if entry.path().extension().is_some_and(|kind| kind == "part") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    pub fn list(&self) -> Value {
        let mut own: Vec<_> = fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let (id, kind) = name.rsplit_once('.')?;
                let platform = PLATFORMS.iter().find(|(of, _)| *of == kind)?.1;
                let bytes = entry.metadata().ok()?.len();
                Some(json!({"id": id, "name": id, "platform": platform, "own": true, "bytes": bytes}))
            })
            .collect();
        own.sort_by_key(|app| (app["id"].to_string(), app["platform"].to_string()));
        let mut published: Vec<_> = releases()
            .into_iter()
            .filter(|(_, release)| release.file.ends_with(".apk"))
            .filter_map(|(id, release)| {
                let bytes = fs::metadata(self.published.join(release.file)).ok()?.len();
                Some(json!({"id": id, "name": release.name, "platform": "android", "own": false, "bytes": bytes}))
            })
            .collect();
        published.sort_by_key(|app| app["name"].to_string());
        own.append(&mut published);
        json!({"apps": own})
    }

    /// Keep an APK or IPA. A new build of an app takes the place of the one before.
    pub fn save(&self, write: impl FnOnce(&mut File) -> Result<()>) -> Result<Value> {
        fs::create_dir_all(&self.folder).map_err(ApiError::storage)?;
        let upload = Upload(self.folder.join(format!("{}.part", random_id()?)));
        let mut file = File::create(&upload.0).map_err(ApiError::storage)?;
        write(&mut file)?;
        file.sync_all().map_err(ApiError::storage)?;
        drop(file);
        let no = |why| ApiError(422, why);
        let (id, kind) = match ipa::is_ipa(&upload.0).map_err(no)? {
            true => (ipa::about(&upload.0).map_err(no)?.id, IPA),
            false => (apk::app_id(&upload.0).map_err(no)?, APK),
        };
        fs::rename(&upload.0, self.own(&id, kind)).map_err(ApiError::storage)?;
        Ok(json!({"id": id, "name": id, "platform": kind.1, "own": true}))
    }

    fn own(&self, id: &str, kind: Kind) -> PathBuf {
        self.folder.join(format!("{id}.{}", kind.0))
    }

    /// The file of an app for that kind of phone, which for a published one is the
    /// file that was published.
    fn find(&self, id: &str, kind: Kind) -> Result<PathBuf> {
        if let Some(release) = releases().remove(id) {
            let file = self.published.join(&release.file);
            let bytes = fs::read(&file).map_err(|_| ApiError::missing())?;
            if format!("{:x}", Sha256::digest(bytes)) != release.sha256 {
                let detail = format!("{} differs from the published app", release.file);
                return Err(ApiError(422, detail));
            }
            return Ok(file);
        }
        // An id never holds what could lead to another folder.
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
        let file = self.own(id, kind);
        match id.chars().all(plain) && file.is_file() {
            true => Ok(file),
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
            ("DELETE", [id]) if !releases().contains_key(*id) => {
                let files: Vec<_> = PLATFORMS.map(|kind| self.find(id, kind)).into();
                if files.iter().all(Result::is_err) {
                    return Err(ApiError::missing());
                }
                for file in files.into_iter().flatten() {
                    fs::remove_file(file).map_err(ApiError::storage)?;
                }
                Ok(ok(json!({"ok": true})))
            }
            ("POST", [id, "install"]) => {
                let value: Value = serde_json::from_slice(body).map_err(ApiError::bad)?;
                let list = value["devices"].as_array().filter(|list| !list.is_empty());
                let serials = list.and_then(|all| all.iter().map(Value::as_str).collect());
                let mut serials: Vec<_> =
                    serials.ok_or_else(|| ApiError::bad("name the phones in `devices`"))?;
                serials.sort_unstable();
                serials.dedup();
                // An app can be kept for both kinds of phone under one id.
                let ios = |serial: &&str| phones.get(serial).is_some_and(|phone| phone.is_ios());
                let (iphones, androids): (Vec<_>, Vec<_>) = serials.into_iter().partition(ios);
                let mut out = Vec::new();
                for (serials, kind, other) in [(androids, APK, IPA), (iphones, IPA, APK)] {
                    if serials.is_empty() {
                        continue;
                    }
                    // With only the other kind, each phone says that it needs its own.
                    let file = self.find(id, kind).or_else(|why| match why.0 {
                        404 => self.find(id, other),
                        _ => Err(why),
                    })?;
                    let app = match file.extension().is_some_and(|kind| kind == IPA.0) {
                        true => ipa::about(&file).map(|about| about.id),
                        false => apk::app_id(&file),
                    };
                    let app = app.map_err(|why| ApiError(422, why))?;
                    out.append(&mut phones.install(&app, &file, &serials, &value));
                }
                out.sort_by_key(|one| one["id"].to_string());
                let good = out.iter().filter(|one| one["ok"] == true).count();
                Ok(ok(
                    json!({"ok": good == out.len(), "installed": good, "phones": out}),
                ))
            }
            _ => Err(ApiError::missing()),
        }
    }
}

/// Pass on what is left of a body that is too large to hold.
pub fn copy(from: impl io::Read, file: &mut File, bytes: u64) -> Result<()> {
    match io::copy(&mut from.take(bytes), file) {
        Ok(got) if got == bytes => Ok(()),
        Ok(_) => Err(ApiError::bad("incomplete request")),
        Err(err) if err.kind() == io::ErrorKind::StorageFull => Err(ApiError(
            507,
            "this computer has too little space left".into(),
        )),
        Err(_) => Err(ApiError(408, "the upload stopped".into())),
    }
}
