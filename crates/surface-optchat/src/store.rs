//! The main log is authoritative. Tree records are an export of derived summaries.
//! Recover in date and index order without replaying writes or mirror calls.

use crate::Facts;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

#[derive(Deserialize, Serialize)]
pub(crate) struct Record<'a> {
    pub i: usize,
    pub kind: &'a str,
    #[serde(default)]
    pub role: Option<&'a str>,
    pub text: String,
    pub size: usize,
    pub date: &'a str,
    #[serde(default)]
    pub facts: Option<Facts>,
}

pub(crate) enum Body {
    Memory(String),
    Disk {
        file: PathBuf,
        offset: u64,
        bytes: usize,
    },
}

impl Body {
    pub fn text(&self) -> Result<String, String> {
        match self {
            Body::Memory(text) => Ok(text.clone()),
            Body::Disk {
                file,
                offset,
                bytes,
            } => {
                let mut f = File::open(file).map_err(|e| e.to_string())?;
                f.seek(SeekFrom::Start(*offset))
                    .map_err(|e| e.to_string())?;
                let mut buf = vec![0; *bytes];
                f.read_exact(&mut buf).map_err(|e| e.to_string())?;
                serde_json::from_slice::<Record>(&buf)
                    .map(|line| line.text)
                    .map_err(|e| e.to_string())
            }
        }
    }
}

pub(crate) fn append(dir: &Path, date: &str, line: &str, tree: &str) -> Result<Body, String> {
    let filename = format!("{date}.jsonl");
    let path = dir.join("main").join(&filename);
    let tree_path = dir.join("tree").join(&filename);
    let mut export = OpenOptions::new()
        .append(true)
        .create(true)
        .open(&tree_path)
        .map_err(|e| e.to_string())?;
    let mut main = OpenOptions::new()
        .append(true)
        .create(true)
        .open(&path)
        .map_err(|e| e.to_string())?;
    let offset = main.metadata().map_err(|e| e.to_string())?.len();
    // Commit the authoritative record last. Never acknowledge a failed write.
    add(&mut export, &tree_path, tree)?;
    add(&mut main, &path, &format!("{line}\n"))?;
    Ok(Body::Disk {
        file: path,
        offset,
        bytes: line.len(),
    })
}

/// Write all of it or, as on a full disk, leave the file as it was. The next
/// record would otherwise be glued to a part of this one.
fn add(file: &mut File, path: &Path, text: &str) -> Result<(), String> {
    let before = file.metadata().map_err(|e| e.to_string())?.len();
    file.write_all(text.as_bytes()).map_err(|e| {
        let _ = cut(path, before);
        e.to_string()
    })
}

/// Windows does not let a file that is open for appending be made shorter.
fn cut(path: &Path, len: u64) -> std::io::Result<()> {
    OpenOptions::new().write(true).open(path)?.set_len(len)
}

pub(crate) fn recover(
    dir: &Path,
    mut visit: impl FnMut(Record<'_>, Body) -> Result<(), String>,
) -> Result<(), String> {
    let main = dir.join("main");
    fs::create_dir_all(&main).map_err(|e| e.to_string())?;
    fs::create_dir_all(dir.join("tree")).map_err(|e| e.to_string())?;
    let mut files = fs::read_dir(main)
        .map_err(|e| e.to_string())?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    files.sort();
    files.retain(|file| file.extension().and_then(|s| s.to_str()) == Some("jsonl"));
    let last = files.last().cloned();
    for file in files {
        let mut reader = BufReader::new(File::open(&file).map_err(|e| e.to_string())?);
        let mut offset = 0;
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let bytes = reader
                .read_until(b'\n', &mut buf)
                .map_err(|e| e.to_string())?;
            if bytes == 0 {
                break;
            }
            if !buf.ends_with(b"\n") {
                if last.as_ref() != Some(&file) {
                    return Err(format!("incomplete chat record at byte {offset}"));
                }
                // Surface was stopped while it wrote this, so nobody was told that
                // it is saved. It must not stay in the way of all that was.
                if serde_json::from_slice::<Record>(&buf).is_err() {
                    cut(&file, offset).map_err(|e| e.to_string())?;
                    break;
                }
                // Only the end of its line is missing.
                OpenOptions::new()
                    .append(true)
                    .open(&file)
                    .and_then(|mut file| file.write_all(b"\n"))
                    .map_err(|e| e.to_string())?;
                reader
                    .read_until(b'\n', &mut buf)
                    .map_err(|e| e.to_string())?;
            }
            let record = serde_json::from_slice(&buf)
                .map_err(|e| format!("invalid chat record at byte {offset}: {e}"))?;
            visit(
                record,
                Body::Disk {
                    file: file.clone(),
                    offset,
                    bytes,
                },
            )?;
            offset += buf.len() as u64;
        }
    }
    Ok(())
}
