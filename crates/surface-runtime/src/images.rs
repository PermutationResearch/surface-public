//! Pictures for `Image` nodes, read from the one folder the host allows.
//!
//! `SURFACE_ASSETS` names that folder. A source is a path inside it, relative
//! or full. Anything else (a file elsewhere, a web address, a broken file) is
//! left unloaded and the node paints as a plain box. A file is decoded once
//! per process, so replacing it on disk needs a restart.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use surface_core::{decode_jpeg, decode_png, Frame};

const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

pub fn load(src: &str) -> Option<Arc<Frame>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Option<Arc<Frame>>>>> = OnceLock::new();
    let root = std::fs::canonicalize(std::env::var_os("SURFACE_ASSETS")?).ok()?;
    // Resolving links and `..` first means the check below sees the real file.
    let path = std::fs::canonicalize(root.join(src)).ok()?;
    if !path.starts_with(&root) {
        return None;
    }
    let mut cache = CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !cache.contains_key(&path) {
        cache.insert(path.clone(), decode(&path).map(Arc::new));
    }
    cache[&path].clone()
}

fn decode(path: &Path) -> Option<Frame> {
    if std::fs::metadata(path).ok()?.len() > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.starts_with(&[0xff, 0xd8]) {
        decode_jpeg(&bytes)
    } else {
        decode_png(&bytes).ok()
    }
}
