//! Reads files out of a ZIP held in memory. Nothing is unpacked to disk.
use crate::{Fault, Result};
use flate2::read::DeflateDecoder;
use std::{collections::HashMap, io::Read};

struct Entry {
    method: u16,
    encrypted: bool,
    crc: u32,
    packed: usize,
    size: usize,
    offset: usize,
}

pub struct Zip {
    data: Vec<u8>,
    entries: HashMap<String, Entry>,
}

const END: usize = 22;

fn bytes(data: &[u8], at: usize, count: usize) -> Result<&[u8]> {
    at.checked_add(count)
        .and_then(|end| data.get(at..end))
        .ok_or_else(|| Fault::package("The package is cut short"))
}
fn u16_at(data: &[u8], at: usize) -> Result<usize> {
    let two = bytes(data, at, 2)?;
    Ok(u16::from_le_bytes([two[0], two[1]]) as usize)
}
fn u32_at(data: &[u8], at: usize) -> Result<usize> {
    let four = bytes(data, at, 4)?;
    Ok(u32::from_le_bytes([four[0], four[1], four[2], four[3]]) as usize)
}

impl Zip {
    pub fn open(data: Vec<u8>) -> Result<Self> {
        // The directory is found from the end, where a comment can follow it.
        let first = data.len().saturating_sub(END + 0xffff);
        let end = (first..=data.len().saturating_sub(END))
            .rev()
            .find(|at| {
                data[*at..].starts_with(b"PK\x05\x06")
                    && u16_at(&data, at + 20).is_ok_and(|note| at + END + note == data.len())
            })
            .ok_or_else(|| Fault::package("The package has no file list"))?;
        let count = u16_at(&data, end + 10)?;
        let mut at = u32_at(&data, end + 16)?;
        if count == 0xffff || at == 0xffff_ffff {
            return Err(Fault::package("ZIP64 packages are not supported"));
        }
        let mut entries = HashMap::new();
        for _ in 0..count {
            if bytes(&data, at, 4)? != b"PK\x01\x02" {
                return Err(Fault::package("The package's file list is damaged"));
            }
            let (name, extra, note) = (
                u16_at(&data, at + 28)?,
                u16_at(&data, at + 30)?,
                u16_at(&data, at + 32)?,
            );
            let title = String::from_utf8_lossy(bytes(&data, at + 46, name)?).into_owned();
            let entry = Entry {
                method: u16_at(&data, at + 10)? as u16,
                encrypted: u16_at(&data, at + 8)? & 1 == 1,
                crc: u32_at(&data, at + 16)? as u32,
                packed: u32_at(&data, at + 20)?,
                size: u32_at(&data, at + 24)?,
                offset: u32_at(&data, at + 42)?,
            };
            entries.insert(title, entry);
            at += 46 + name + extra + note;
        }
        Ok(Self { data, entries })
    }

    pub fn has(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    pub fn read(&self, name: &str, limit: usize) -> Result<Vec<u8>> {
        let entry = self
            .entries
            .get(name)
            .ok_or_else(|| Fault::package(format!("The package has no {name}")))?;
        if entry.encrypted {
            return Err(Fault::package("The package is encrypted"));
        }
        if entry.size > limit || !matches!(entry.method, 0 | 8) {
            let detail = "A file in the package is too large or packed in an unknown way";
            return Err(Fault::new(413, "INVALID_PACKAGE", detail));
        }
        let head = entry.offset;
        if bytes(&self.data, head, 4)? != b"PK\x03\x04" {
            return Err(Fault::package("A file in the package is damaged"));
        }
        let start = head + 30 + u16_at(&self.data, head + 26)? + u16_at(&self.data, head + 28)?;
        let packed = bytes(&self.data, start, entry.packed)?;
        let mut out = Vec::with_capacity(entry.size);
        // One byte more than it says it has, so a file that lies is noticed.
        let most = entry.size as u64 + 1;
        let read = if entry.method == 0 {
            packed.take(most).read_to_end(&mut out)
        } else {
            DeflateDecoder::new(packed).take(most).read_to_end(&mut out)
        };
        let mut sum = flate2::Crc::new();
        sum.update(&out);
        if read.is_err() || out.len() != entry.size || sum.sum() != entry.crc {
            return Err(Fault::package("A file in the package is damaged"));
        }
        Ok(out)
    }
}
