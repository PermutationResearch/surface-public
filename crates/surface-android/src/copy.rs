//! Copies of a prepared phone: its apps, settings and files, under a new name.
//!
//! A disk that clones files (APFS, Btrfs, XFS) shares what is equal, so a copy
//! takes little until the two differ.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::sdk::{is_name, Sdk};
use crate::throwaway;

/// What belongs to one run of the emulator, or names the first phone's folder,
/// and is made anew at the next start.
const LEFT_OUT: [&str; 4] = [
    "snapshots",
    "hardware-qemu.ini",
    "emu-launch-params.txt",
    "tmpAdbCmds",
];

impl Sdk {
    /// Copy a phone that is off. The copy starts afresh, not from a saved state.
    /// It has the same Android identity and accounts as the first one.
    pub fn copy(&self, from: &str, to: &str) -> Result<(), String> {
        let home = self.home()?;
        let off = || match throwaway::is_running(self, from)? {
            true => Err(format!(
                "turn {from} off first, its files change while it is on"
            )),
            false => Ok(()),
        };
        copy(&home.here, &home.theirs, self.is_windows(), from, to, &off)
    }

    /// The first of `NAME_2`, `NAME_3` and so on that no phone has.
    pub fn free_name(&self, name: &str) -> Result<String, String> {
        let known = self.phones()?;
        (2..10_000)
            .map(|number| format!("{name}_{number}"))
            .find(|name| !known.contains(name))
            .ok_or_else(|| format!("{name} has too many copies"))
    }
}

fn copy(
    home: &Path,
    theirs: &str,
    windows: bool,
    from: &str,
    to: &str,
    off: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    if !is_name(from) || !is_name(to) {
        return Err("a phone's name may hold letters, digits, dots, dashes and underscores".into());
    }
    let folder = |name: &str| home.join(format!("{name}.avd"));
    let known = |name: &str| home.join(format!("{name}.ini"));
    let old = fs::read_to_string(known(from)).map_err(|_| format!("there is no phone {from}"))?;
    if !folder(from).is_dir() {
        return Err(format!(
            "{from} does not keep its files in {}",
            home.display()
        ));
    }
    if known(to).exists() || folder(to).exists() {
        return Err(format!("there is already a phone {to}"));
    }
    off()?;
    // Under another name until it is whole, so that one cut off is never started.
    let part = home.join(format!("{to}.copying"));
    let _ = fs::remove_dir_all(&part);
    let made = (|| {
        files(&folder(from), &part, true)?;
        let config = part.join("config.ini");
        let text = fs::read_to_string(&config).map_err(|err| err.to_string())?;
        fs::write(&config, renamed(&text, from, to)).map_err(|err| err.to_string())?;
        // It may have been started while it was copied.
        off()?;
        fs::rename(&part, folder(to)).map_err(|err| err.to_string())?;
        let slash = if windows { '\\' } else { '/' };
        let target = old
            .lines()
            .find(|line| line.starts_with("target="))
            .map_or(String::new(), |line| format!("{line}\n"));
        let ini = format!("avd.ini.encoding=UTF-8\npath={theirs}{slash}{to}.avd\npath.rel=avd{slash}{to}.avd\n{target}");
        // Last, as it is what makes the phone known.
        fs::write(known(to), ini).map_err(|err| {
            let _ = fs::remove_dir_all(folder(to));
            err.to_string()
        })
    })();
    made.map_err(|why| {
        let _ = fs::remove_dir_all(&part);
        format!("could not copy {from}: {why}")
    })
}

fn files(from: &Path, to: &Path, top: bool) -> Result<(), String> {
    let failed = |path: &Path, err: std::io::Error| format!("{}: {err}", path.display());
    fs::create_dir_all(to).map_err(|err| failed(to, err))?;
    for entry in fs::read_dir(from).map_err(|err| failed(from, err))? {
        let entry = entry.map_err(|err| failed(from, err))?;
        let (path, name) = (entry.path(), entry.file_name());
        let text = name.to_string_lossy();
        if text.ends_with(".lock") || (top && LEFT_OUT.contains(&&*text)) {
            continue;
        }
        let new = to.join(&name);
        let kind = fs::metadata(&path).map_err(|err| failed(&path, err))?;
        if kind.is_dir() {
            files(&path, &new, false)?;
        } else if kind.is_file() {
            fs::copy(&path, &new).map_err(|err| failed(&path, err))?;
            if text.ends_with(".qcow2") {
                on_its_own(&new, from).map_err(|err| failed(&new, err))?;
            }
        }
    }
    Ok(())
}

/// The settings with the new name, and with paths into the new folder.
fn renamed(config: &str, from: &str, to: &str) -> String {
    let (old, new) = (format!("{from}.avd"), format!("{to}.avd"));
    let (new_slash, new_back) = (format!("{new}/"), format!("{new}\\"));
    config
        .lines()
        .map(|line| {
            let line = line.trim_end();
            let key = line.split('=').next().unwrap_or("").trim();
            match key {
                "AvdId" | "avd.ini.displayname" | "avd.id" | "avd.name" => format!("{key}={to}\n"),
                _ => {
                    let mut parts: Vec<&str> = line.split_inclusive(['/', '\\']).collect();
                    for part in parts.iter_mut().skip(1) {
                        let name = part.trim_end_matches(['/', '\\']);
                        if name == old {
                            *part = if name.len() == part.len() {
                                &new
                            } else if part.ends_with('/') {
                                &new_slash
                            } else {
                                &new_back
                            };
                        }
                    }
                    parts.concat() + "\n"
                }
            }
        })
        .collect()
}

/// A disk that holds only what changed names the file it changes, and names it by
/// its whole path. In a copy that would be the first phone's file, so it is named
/// without a folder, which means the one beside it.
fn on_its_own(disk: &Path, first: &Path) -> std::io::Result<()> {
    let mut file = File::options().read(true).write(true).open(disk)?;
    let mut head = [0; 20];
    if file.read_exact(&mut head).is_err() || head[..4] != *b"QFI\xfb" {
        return Ok(());
    }
    let place = u64::from_be_bytes(head[8..16].try_into().unwrap_or_default());
    let size = u32::from_be_bytes(head[16..].try_into().unwrap_or_default());
    if place == 0 || size == 0 || size > 1023 {
        return Ok(());
    }
    let mut name = vec![0; size as usize];
    file.seek(SeekFrom::Start(place))?;
    file.read_exact(&mut name)?;
    let name = String::from_utf8_lossy(&name).replace('\\', "/");
    let Some((folder, base)) = name.rsplit_once('/') else {
        return Ok(());
    };
    // One that lies elsewhere, as in the SDK, is shared by all and never written.
    let same = folder.rsplit('/').next() == first.file_name().and_then(|name| name.to_str());
    if !same || !first.join(base).exists() {
        return Ok(());
    }
    let mut new = base.as_bytes().to_vec();
    let short = new.len() as u32;
    new.resize(size as usize, 0);
    file.seek(SeekFrom::Start(place))?;
    file.write_all(&new)?;
    file.seek(SeekFrom::Start(16))?;
    file.write_all(&short.to_be_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::path::PathBuf;

    fn home(name: &str) -> PathBuf {
        let home = std::env::temp_dir().join(format!("surface-copy-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let phone = home.join("A.avd");
        fs::create_dir_all(phone.join("snapshots/default_boot")).unwrap();
        fs::create_dir_all(phone.join("hardware-qemu.ini.lock")).unwrap();
        fs::create_dir_all(phone.join("data/misc")).unwrap();
        fs::write(phone.join("data/misc/wifi"), "home").unwrap();
        fs::write(phone.join("hardware-qemu.ini"), "path=/x/A.avd").unwrap();
        fs::write(phone.join("userdata-qemu.img"), "apps").unwrap();
        let config = "AvdId=A\r\navd.ini.displayname=A\ntag.id=aosp_atd\nsdcard.path=/h/A.avd/sd.img\nskin=/sdk/A.avdx\n";
        fs::write(phone.join("config.ini"), config).unwrap();
        fs::write(home.join("A.ini"), "path=/h/A.avd\ntarget=android-34\n").unwrap();
        home
    }

    fn disk(base: &str) -> Vec<u8> {
        let mut disk = b"QFI\xfb\0\0\0\x03".to_vec();
        disk.extend(64u64.to_be_bytes());
        disk.extend((base.len() as u32).to_be_bytes());
        disk.resize(64, 7);
        disk.extend(base.as_bytes());
        disk.extend(b"what follows");
        disk
    }

    fn base(path: &Path) -> String {
        let disk = fs::read(path).unwrap();
        let size = u32::from_be_bytes(disk[16..20].try_into().unwrap()) as usize;
        assert!(disk.ends_with(b"what follows"));
        String::from_utf8(disk[64..64 + size].to_vec()).unwrap()
    }

    #[test]
    fn a_copy_is_whole_and_does_not_lean_on_the_first() {
        let home = home("whole");
        let phone = home.join("A.avd");
        fs::write(
            phone.join("userdata-qemu.img.qcow2"),
            disk("/h/A.avd/userdata-qemu.img"),
        )
        .unwrap();
        fs::write(
            phone.join("vendor.img.qcow2"),
            disk("/sdk/arm64/vendor.img"),
        )
        .unwrap();
        copy(&home, "/h", false, "A", "B", &|| Ok(())).unwrap();

        let new = home.join("B.avd");
        assert_eq!(
            base(&new.join("userdata-qemu.img.qcow2")),
            "userdata-qemu.img"
        );
        assert_eq!(base(&new.join("vendor.img.qcow2")), "/sdk/arm64/vendor.img");
        assert_eq!(
            base(&phone.join("userdata-qemu.img.qcow2")),
            "/h/A.avd/userdata-qemu.img"
        );
        assert_eq!(
            fs::read_to_string(new.join("data/misc/wifi")).unwrap(),
            "home"
        );
        for left in ["snapshots", "hardware-qemu.ini", "hardware-qemu.ini.lock"] {
            assert!(!new.join(left).exists(), "{left}");
        }
        assert_eq!(
            fs::read_to_string(new.join("config.ini")).unwrap(),
            "AvdId=B\navd.ini.displayname=B\ntag.id=aosp_atd\nsdcard.path=/h/B.avd/sd.img\nskin=/sdk/A.avdx\n"
        );
        assert_eq!(
            fs::read_to_string(home.join("B.ini")).unwrap(),
            "avd.ini.encoding=UTF-8\npath=/h/B.avd\npath.rel=avd/B.avd\ntarget=android-34\n"
        );
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn nothing_is_left_of_a_copy_that_was_not_made() {
        let home = home("refused");
        let refused = |to: &str, off: &dyn Fn() -> Result<(), String>| {
            copy(&home, "/h", false, "A", to, off).unwrap_err()
        };
        assert!(refused("A", &|| Ok(())).contains("already"));
        assert!(refused("../B", &|| Ok(())).contains("may hold"));
        assert!(copy(&home, "/h", false, "C", "B", &|| Ok(())).is_err());
        // Started while it was copied.
        let asked = Cell::new(0);
        let started = || {
            asked.set(asked.get() + 1);
            if asked.get() > 1 {
                Err("it is on".into())
            } else {
                Ok(())
            }
        };
        assert!(refused("B", &started).contains("it is on"));
        assert_eq!(asked.get(), 2);
        let mut left: Vec<_> = fs::read_dir(&home)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        left.sort();
        assert_eq!(left, ["A.avd", "A.ini"]);
        fs::remove_dir_all(&home).unwrap();
    }
}
