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
    let mut export = OpenOptions::new()
        .append(true)
        .create(true)
        .open(dir.join("tree").join(&filename))
        .map_err(|e| e.to_string())?;
    let mut main = OpenOptions::new()
        .append(true)
        .create(true)
        .open(&path)
        .map_err(|e| e.to_string())?;
    let offset = main.metadata().map_err(|e| e.to_string())?.len();
    // Commit the authoritative record last. Never acknowledge a failed write.
    export
        .write_all(tree.as_bytes())
        .map_err(|e| e.to_string())?;
    main.write_all(format!("{line}\n").as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(Body::Disk {
        file: path,
        offset,
        bytes: line.len(),
    })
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
    for file in files {
        if file.extension().and_then(|s| s.to_str()) != Some("jsonl") {
            continue;
        }
        let mut reader = BufReader::new(File::open(&file).map_err(|e| e.to_string())?);
        let mut offset = 0;
        let mut buf = String::new();
        loop {
            buf.clear();
            let bytes = reader.read_line(&mut buf).map_err(|e| e.to_string())?;
            if bytes == 0 {
                break;
            }
            if !buf.ends_with('\n') {
                return Err(format!("incomplete chat record at byte {offset}"));
            }
            let record = serde_json::from_str(&buf)
                .map_err(|e| format!("invalid chat record at byte {offset}: {e}"))?;
            visit(
                record,
                Body::Disk {
                    file: file.clone(),
                    offset,
                    bytes,
                },
            )?;
            offset += bytes as u64;
        }
    }
    Ok(())
}
