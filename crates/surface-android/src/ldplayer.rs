//! The phones of LDPlayer, an Android emulator for Windows, through its own
//! `ldconsole.exe`. An instance that is on is an ordinary phone to `adb`; this
//! adds the ones that are off, and starts, stops and copies them.

use std::env;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::adb::Adb;

const LIMIT: Duration = Duration::from_secs(20);
/// A copy is a whole disk.
const COPY_LIMIT: Duration = Duration::from_secs(1800);

#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub index: u16,
    pub title: String,
    pub on: bool,
}

impl Instance {
    /// Its names in `adb`: found by itself, or connected to by address.
    pub fn serials(&self) -> [String; 2] {
        let port = 5554 + u32::from(self.index) * 2;
        [
            format!("emulator-{port}"),
            format!("127.0.0.1:{}", port + 1),
        ]
    }
}

/// Runs `ldconsole.exe` as `Adb` runs `adb`: with a limit, and saying why not.
#[derive(Clone, Debug)]
pub struct LdPlayer {
    console: Adb,
}

impl LdPlayer {
    /// `SURFACE_LDPLAYER` names the program or its folder, or is `off`. Without
    /// it LDPlayer is looked for where it is usually installed.
    pub fn find() -> Option<Self> {
        let given = env::var("SURFACE_LDPLAYER").unwrap_or_default();
        let places: Vec<PathBuf> = match given.trim() {
            "off" => return None,
            "" if cfg!(windows) => ["LDPlayer14", "LDPlayer9", "LDPlayer4.0"]
                .map(|version| Path::new(r"C:\LDPlayer").join(version))
                .into(),
            "" => return None,
            path => vec![path.into()],
        };
        places
            .into_iter()
            .map(|path| match path.is_dir() {
                true => path.join("ldconsole.exe"),
                false => path,
            })
            .find(|path| path.is_file())
            .map(|path| Self::at(&path))
    }

    pub fn at(console: &Path) -> Self {
        Self {
            console: Adb::new(console.to_string_lossy()),
        }
    }

    pub fn instances(&self) -> Result<Vec<Instance>, String> {
        let out = self.ask(&["list2"], LIMIT)?;
        Ok(out.lines().filter_map(read).collect())
    }

    pub fn launch(&self, index: u16) -> Result<(), String> {
        self.ask(&["launch", "--index", &index.to_string()], LIMIT)
            .map(drop)
    }

    pub fn quit(&self, index: u16) -> Result<(), String> {
        self.ask(&["quit", "--index", &index.to_string()], LIMIT)
            .map(drop)
    }

    pub fn copy(&self, from: u16, to: &str) -> Result<(), String> {
        let from = from.to_string();
        self.ask(&["copy", "--name", to, "--from", &from], COPY_LIMIT)?;
        // It ends well also when it did nothing, as with a full disk.
        match self.instances()?.iter().any(|one| one.title == to) {
            true => Ok(()),
            false => Err(format!("LDPlayer did not make {to}")),
        }
    }

    fn ask(&self, args: &[&str], limit: Duration) -> Result<String, String> {
        self.console
            .run(args, limit)
            .map_err(|why| format!("LDPlayer: {why}"))
    }
}

/// A line of `list2`: the index, the title, two window handles, whether it is on
/// and two process ids, and in newer versions the width, height and density. The
/// title may hold commas itself.
fn read(line: &str) -> Option<Instance> {
    let parts: Vec<&str> = line.trim().split(',').collect();
    let is_number = |part: &&&str| part.trim().parse::<i64>().is_ok();
    let numbers = parts.iter().rev().take_while(is_number).count();
    let after = if numbers >= 8 && parts.len() >= 10 {
        8
    } else {
        5
    };
    let title = parts.get(1..parts.len().checked_sub(after)?)?.join(",");
    if title.is_empty() || numbers < after {
        return None;
    }
    Some(Instance {
        index: parts[0].trim().parse().ok()?,
        title,
        on: parts[parts.len() - after + 2].trim() == "1",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instances_are_read_from_old_and_new_versions() {
        let is = |line, index, title: &str, on| {
            let title = title.to_string();
            assert_eq!(read(line), Some(Instance { index, title, on }), "{line}");
        };
        is(
            "0,LDPlayer,2032678,1704928,1,7456,3500",
            0,
            "LDPlayer",
            true,
        );
        is(
            "1,LDPlayer-1,0,0,0,-1,-1,1080,1920,440\r",
            1,
            "LDPlayer-1",
            false,
        );
        is(
            "12,Shop, Lyon,0,0,1,5,6,540,960,240",
            12,
            "Shop, Lyon",
            true,
        );
        for not in [
            "",
            "player is running",
            "x,LDPlayer,0,0,0,-1,-1",
            "3,,0,0,0,-1,-1",
        ] {
            assert_eq!(read(not), None, "{not}");
        }
    }

    #[test]
    fn each_has_its_own_port() {
        let one = |index| Instance {
            index,
            title: String::new(),
            on: true,
        };
        assert_eq!(one(0).serials(), ["emulator-5554", "127.0.0.1:5555"]);
        assert_eq!(one(6).serials(), ["emulator-5566", "127.0.0.1:5567"]);
    }
}
