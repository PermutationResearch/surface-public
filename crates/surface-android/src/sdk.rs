//! The Android SDK on this computer, and the emulated phones it can start.
//! Works on Windows, macOS and Linux, and in Linux inside Windows with the
//! Windows emulator.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::emulator::{local, run};
use crate::host::{self, Memory};

/// What one more phone takes, and what the computer itself needs to stay usable.
pub const ROOM_MB: u64 = 3000;
/// The first start has no saved state to come back from, and takes more.
const FIRST_ROOM_MB: u64 = 4000;
/// The memory of a small phone. Android 14 with Google's services ends apps and
/// gets slow with much less.
const SMALL_MB: u64 = 1536;
/// What a small phone takes, measured as about 900 MB less.
pub const SMALL_ROOM_MB: u64 = 2100;

#[derive(Clone, Debug)]
pub struct Sdk {
    root: PathBuf,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct How {
    pub window: bool,
    /// Even when the computer has little memory left.
    pub force: bool,
    /// Without its saved state, which may be broken.
    pub fresh: bool,
    /// With less memory and no saved state, for a computer that has little.
    pub small: bool,
}

/// A folder as Surface sees it, and as the emulator does. They differ only for
/// Linux inside Windows.
struct Home {
    here: PathBuf,
    theirs: String,
}

impl Sdk {
    /// Looks where Android Studio and the command-line tools put it. `adb` is the
    /// program Surface was told to use, which lies in the SDK too.
    pub fn find(adb: &str) -> Result<Self, String> {
        let mut places: Vec<PathBuf> = Vec::new();
        if let Some(root) = Path::new(adb).parent().and_then(Path::parent) {
            places.push(root.into());
        }
        let var = |name: &str| env::var_os(name).map(PathBuf::from);
        places.extend(
            ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
                .into_iter()
                .filter_map(var),
        );
        if let Some(home) = var("USERPROFILE").or_else(|| var("HOME")) {
            places.extend(["Android/Sdk", "Library/Android/sdk"].map(|path| home.join(path)));
        }
        places.extend(var("LOCALAPPDATA").map(|path| path.join("Android/Sdk")));
        places.push("/usr/lib/android-sdk".into());
        places
            .into_iter()
            .map(|root| Self { root })
            .find(|sdk| sdk.tool("emulator", "emulator").is_some())
            .ok_or_else(|| {
                "Android's emulator is not installed. Install Android Studio, or set ANDROID_HOME to the SDK's folder".into()
            })
    }

    fn tool(&self, folder: &str, name: &str) -> Option<PathBuf> {
        let folder = self.root.join(folder);
        [format!("{name}.exe"), name.into()]
            .map(|name| folder.join(name))
            .into_iter()
            .find(|path| path.is_file())
    }

    pub fn adb(&self) -> Option<PathBuf> {
        self.tool("platform-tools", "adb")
    }

    fn emulator(&self) -> Result<PathBuf, String> {
        self.tool("emulator", "emulator")
            .ok_or_else(|| "the emulator is gone from the SDK".into())
    }

    /// Whether the phones are Windows programs, also seen from Linux inside it.
    fn is_windows(&self) -> bool {
        self.emulator()
            .is_ok_and(|path| path.extension().is_some_and(|end| end == "exe"))
    }

    pub fn memory(&self) -> Option<Memory> {
        host::memory(self.is_windows())
    }

    /// The names of the phones made on this computer, running or not.
    pub fn phones(&self) -> Result<Vec<String>, String> {
        let out = Command::new(self.emulator()?)
            .arg("-list-avds")
            .stdin(Stdio::null())
            .output()
            .map_err(|err| format!("could not run the emulator: {err}"))?;
        // Some versions print remarks between the names.
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|name| is_name(name))
            .map(str::to_string)
            .collect())
    }

    /// Start a phone, made first when there is none by that name.
    pub fn start(&self, name: &str, how: How, output: Option<&Path>) -> Result<Child, String> {
        if !is_name(name) {
            return Err(
                "a phone's name may hold letters, digits, dots, dashes and underscores".into(),
            );
        }
        let is_new = !self.phones()?.iter().any(|known| known == name);
        if let Some(memory) = self.memory().filter(|_| !how.force) {
            has_room(memory, is_new, how.small)?;
        }
        if is_new {
            self.create(name)?;
        } else if how.small {
            // It starts without its saved state, which is as large as a phone's
            // memory and of no use after this start.
            if let Ok(home) = self.home() {
                let _ = fs::remove_dir_all(saved_state(&home.here, name));
            }
        }
        run(&self.emulator()?, &args(name, how), output)
    }

    fn create(&self, name: &str) -> Result<(), String> {
        let abi = if env::consts::ARCH == "aarch64" {
            "arm64-v8a"
        } else {
            "x86_64"
        };
        let (api, tag) = newest_image(&self.root.join("system-images"), abi).ok_or_else(|| {
            format!("no Android image to make a phone from. Get one with: sdkmanager \"system-images;android-34;google_apis;{abi}\"")
        })?;
        let home = self.home()?;
        let slash = if self.is_windows() { '\\' } else { '/' };
        let folder = home.here.join(format!("{name}.avd"));
        let write = || -> std::io::Result<()> {
            fs::create_dir_all(&folder)?;
            fs::write(
                folder.join("config.ini"),
                config(name, &api, &tag, abi, slash),
            )?;
            // Last, as it is what makes the phone known.
            fs::write(
                home.here.join(format!("{name}.ini")),
                format!(
                    "avd.ini.encoding=UTF-8\npath={}{slash}{name}.avd\npath.rel=avd{slash}{name}.avd\ntarget={api}\n",
                    home.theirs
                ),
            )
        };
        write().map_err(|err| format!("could not make the phone: {err}"))
    }

    /// Where the emulator keeps its phones.
    fn home(&self) -> Result<Home, String> {
        let given = env::var_os("ANDROID_AVD_HOME").map(PathBuf::from);
        let user = || {
            if self.is_windows() && cfg!(unix) {
                let out = Command::new("cmd.exe")
                    .args(["/c", "echo %USERPROFILE%"])
                    .stdin(Stdio::null())
                    .output()
                    .ok()?;
                let theirs = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let theirs = format!("{theirs}\\.android\\avd");
                return Some(Home {
                    here: local(&theirs),
                    theirs,
                });
            }
            let home = env::var_os("USERPROFILE")
                .filter(|_| cfg!(windows))
                .or_else(|| env::var_os("HOME"))?;
            let here = PathBuf::from(home).join(".android").join("avd");
            Some(Home {
                theirs: here.to_string_lossy().into(),
                here,
            })
        };
        match given {
            Some(here) => Some(Home {
                theirs: here.to_string_lossy().into(),
                here,
            }),
            None => user(),
        }
        .ok_or_else(|| "could not find your home folder".into())
    }
}

fn is_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '.'])
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

fn args(name: &str, how: How) -> Vec<String> {
    let mut args: Vec<String> = [
        "-avd",
        name,
        "-no-audio",
        "-no-boot-anim",
        "-netdelay",
        "none",
        "-netspeed",
        "full",
    ]
    .map(String::from)
    .into();
    if !how.window {
        args.push("-no-window".into());
    }
    if how.fresh {
        args.push("-no-snapshot-load".into());
    }
    if how.small {
        // The emulator raises a smaller `-memory` to 2560, so the program inside
        // it is told, which takes all that follows -qemu. The emulator then cannot
        // load the state it saves, and hangs trying, so it keeps none, and no
        // file as large as its memory to save it in.
        let memory = SMALL_MB.to_string();
        let more = [
            "-no-snapshot",
            "-feature",
            "-QuickbootFileBacked",
            "-qemu",
            "-m",
            &memory,
        ];
        args.extend(more.map(String::from));
    }
    args
}

fn saved_state(home: &Path, name: &str) -> PathBuf {
    home.join(format!("{name}.avd"))
        .join("snapshots")
        .join("default_boot")
}

fn room(is_new: bool, small: bool) -> u64 {
    let room = if is_new { FIRST_ROOM_MB } else { ROOM_MB };
    if small {
        room - (ROOM_MB - SMALL_ROOM_MB)
    } else {
        room
    }
}

fn has_room(memory: Memory, is_new: bool, small: bool) -> Result<(), String> {
    let needs = room(is_new, small);
    if memory.free_mb >= needs {
        return Ok(());
    }
    let gb = |mb: u64| mb as f64 / 1024.0;
    let what = match (is_new, small) {
        (true, true) => "a new small phone",
        (true, false) => "a new phone",
        (false, true) => "a small phone",
        (false, false) => "a phone",
    };
    let mut why = format!(
        "this computer has {:.1} GB of memory free and {what} needs about {:.1} GB. Close something, or restart a phone that has been on for long, as it keeps what it once used",
        gb(memory.free_mb),
        gb(needs)
    );
    if !small && memory.free_mb >= room(is_new, true) {
        why += &format!(
            ". A small phone fits, as it needs about {:.1} GB",
            gb(room(is_new, true))
        );
    }
    Err(why)
}

/// The newest Android with this processor, as `android-34` and `google_apis`.
fn newest_image(images: &Path, abi: &str) -> Option<(String, String)> {
    let mut found: Vec<(u32, String, String)> = Vec::new();
    for entry in fs::read_dir(images).ok()?.flatten() {
        let api = entry.file_name().to_string_lossy().into_owned();
        let Some(number) = api
            .strip_prefix("android-")
            .and_then(|number| number.parse().ok())
        else {
            continue;
        };
        let tag = ["google_apis", "default", "google_apis_playstore"]
            .into_iter()
            .find(|tag| {
                entry
                    .path()
                    .join(tag)
                    .join(abi)
                    .join("system.img")
                    .is_file()
            });
        if let Some(tag) = tag {
            found.push((number, api, tag.into()));
        }
    }
    found.into_iter().max().map(|(_, api, tag)| (api, tag))
}

fn config(name: &str, api: &str, tag: &str, abi: &str, slash: char) -> String {
    let cpu = if abi == "x86_64" { "x86_64" } else { "arm64" };
    // Linux servers often have no graphics card, and there it picks software.
    let gpu = if slash == '/' && cfg!(target_os = "linux") {
        "auto"
    } else {
        "host"
    };
    let image = ["system-images", api, tag, abi, ""].join(&slash.to_string());
    format!(
        "AvdId={name}\navd.ini.displayname={name}\navd.ini.encoding=UTF-8\nabi.type={abi}\nhw.cpu.arch={cpu}\nhw.cpu.ncore=4\nhw.ramSize=2560\nhw.lcd.width=1080\nhw.lcd.height=2400\nhw.lcd.density=420\nhw.gpu.enabled=yes\nhw.gpu.mode={gpu}\nhw.keyboard=yes\nhw.audioInput=no\nhw.camera.back=none\nhw.camera.front=none\nhw.sdCard=no\ndisk.dataPartition.size=6G\nfastboot.forceColdBoot=no\nimage.sysdir.1={image}\ntag.id={tag}\ntarget={api}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_phone_gets_the_newest_android_for_its_processor() {
        let dir = env::temp_dir().join(format!("surface-images-{}", std::process::id()));
        for path in [
            "android-9/google_apis/x86_64",
            "android-34/google_apis/x86_64",
            "android-35/google_apis/arm64-v8a",
            "android-34-ext8/google_apis/x86_64",
        ] {
            fs::create_dir_all(dir.join(path)).unwrap();
            fs::write(dir.join(path).join("system.img"), "").unwrap();
        }
        let newest = |abi| newest_image(&dir, abi).map(|(api, _)| api);
        assert_eq!(newest("x86_64").as_deref(), Some("android-34"));
        assert_eq!(newest("arm64-v8a").as_deref(), Some("android-35"));
        assert_eq!(newest("riscv"), None);
        fs::remove_dir_all(&dir).unwrap();

        let text = config("A", "android-34", "google_apis", "x86_64", '\\');
        assert!(text.contains("image.sysdir.1=system-images\\android-34\\google_apis\\x86_64\\\n"));
        let mac = config("A", "android-35", "google_apis", "arm64-v8a", '/');
        assert!(mac.contains("hw.cpu.arch=arm64\n"), "{mac}");
    }

    #[test]
    fn a_phone_that_does_not_fit_is_not_started() {
        let memory = |free_mb| Memory {
            free_mb,
            total_mb: 16000,
        };
        assert!(has_room(memory(ROOM_MB), false, false).is_ok());
        let why = has_room(memory(2048), true, false).unwrap_err();
        assert!(why.contains("2.0 GB of memory free"), "{why}");
        assert!(!why.contains("small"), "{why}");
        let why = has_room(memory(2560), false, false).unwrap_err();
        assert!(
            why.ends_with("A small phone fits, as it needs about 2.1 GB"),
            "{why}"
        );
        assert!(has_room(memory(2560), false, true).is_ok());
        let why = has_room(memory(2560), true, true).unwrap_err();
        assert!(
            why.contains("a new small phone needs about 3.0 GB"),
            "{why}"
        );
    }

    #[test]
    fn a_small_phone_is_told_its_memory_last() {
        let how = How {
            small: true,
            fresh: true,
            ..How::default()
        };
        let args = args("A", how);
        let inner = args.iter().position(|arg| arg == "-qemu").unwrap();
        assert_eq!(args[inner..], ["-qemu", "-m", "1536"]);
        assert!(args[..inner].contains(&"-no-snapshot".to_string()));
        assert!(args[..inner].contains(&"-QuickbootFileBacked".to_string()));
        assert!(saved_state(Path::new("avd"), "A").ends_with("A.avd/snapshots/default_boot"));
        assert!(args[..inner].contains(&"-no-snapshot-load".to_string()));
        assert!(!self::args("A", How::default()).contains(&"-qemu".to_string()));
    }

    #[test]
    fn a_name_cannot_be_an_option_or_a_path() {
        for bad in ["", "-wipe-data", "../x", "a b", "a/b", ".."] {
            assert!(!is_name(bad), "{bad}");
        }
        assert!(is_name("Pixel_A"));
    }
}
