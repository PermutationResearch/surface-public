//! Real Android phones and emulators. The apps on them are the installed apps,
//! not a drawing of one: screens come from the phone, and a tap is a real tap.
//!
//! Every phone remembers who is driving it, where they last touched, what they
//! did, and the notes people left for them. An emulator that crashes or freezes
//! is started again; one that somebody closed is left closed.

pub mod adb;
pub mod apk;
mod apps;
mod controls;
mod copy;
pub mod emulator;
mod failure;
pub mod fingerprint;
mod guest;
pub mod host;
pub mod hvf;
pub mod hvf_binding;
mod ios;
pub mod ipa;
#[cfg(unix)]
pub mod iphone;
pub mod layers;
pub mod ldplayer;
pub mod media;
mod procedure;
pub mod record;
pub mod samsung;
pub mod sdk;
mod session;
pub mod simulator;
mod slim;
mod stats;
mod still;
pub mod throwaway;
mod together;
mod vphone;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use adb::{quote, Adb};
use emulator::{Emulator, OnPort};
use host::Memory;
use layers::{Layer, Layers, Query};
use ldplayer::LdPlayer;
use record::{clip, word, Activity, Notes};
use sdk::{short_of_memory, How, Sdk};
use session::{Fail, Reader, Shell};
use slim::Slim;
use stats::Stats;

const QUICK: Duration = Duration::from_secs(60);
const SLOW: Duration = Duration::from_secs(25);
/// The longest wait for an app to be put on a phone.
const INSTALL_LIMIT: Duration = Duration::from_secs(300);
/// Between two readings of a screen that something is awaited on.
const WAIT_STEP: Duration = Duration::from_millis(250);
/// Phones that an app is put on at the same time. Android compiles it then, and
/// all emulators do that on this one computer.
const INSTALLS: usize = 16;
const INSTALLS_HERE: usize = 4;
/// The longest wait for an app to appear.
const SWITCH_LIMIT: Duration = Duration::from_secs(3);
/// The longest wait for an app to fill its window. Some, such as a game, never do.
const EMPTY_LIMIT: Duration = Duration::from_millis(1500);
/// The longest wait after a touch for a screen that is not the one from before.
/// A touch that changes nothing costs this once.
const SAME_LIMIT: Duration = Duration::from_millis(2000);
/// A healthy phone answers this in well under a tenth of a second.
const PROBE: Duration = Duration::from_secs(4);
/// The longest wait for a window, as after a phone wakes.
const WINDOW_LIMIT: Duration = Duration::from_secs(8);

/// `adb` loses sight of every phone for a moment when it restarts itself.
const REALLY_GONE: Duration = Duration::from_secs(3);
const START_LIMIT: Duration = Duration::from_secs(180);
/// A throwaway phone always starts for the first time, which took over six
/// minutes on a slow disk. One whose emulator ends is noticed at once.
pub const FIRST_START_LIMIT: Duration = Duration::from_secs(900);
const BOOTING: &str = "still starting";
const CLOSE_LIMIT: Duration = Duration::from_secs(20);
/// The program needs a moment after it lets go of the phone's files.
const CLOSED: Duration = Duration::from_secs(3);
/// A phone that answers nothing for this long, and this often, is frozen. Less
/// could be a computer that is only busy.
const FROZEN: Duration = Duration::from_secs(30);
const FROZEN_MISSES: u32 = 4;
/// Longer, as a phone that starts says nothing for a while.
const FROZEN_START: Duration = Duration::from_secs(50);
/// A phone that keeps crashing is left alone after this many starts.
const STARTS: usize = 3;
const STARTS_WITHIN: Duration = Duration::from_secs(600);
/// An emulator that answered this recently still has its port.
const HEARD: Duration = Duration::from_secs(1);
const REPLACED: &str = "this phone is gone, and another one has taken its place";
/// LDPlayer is asked for its instances this often.
const LD_FRESH: Duration = Duration::from_secs(5);
/// How often the phones that wait for memory are tried again. Memory comes
/// free without telling anybody.
const WAITING_RETRY: Duration = Duration::from_secs(3);
/// A claim on a known phone trusts a look at the list this recent. `watch`
/// lets no more than this go by between two looks.
const FRESH: Duration = Duration::from_secs(5);

#[derive(Clone, Debug)]
struct Info {
    name: String,
    model: String,
    android: String,
    width: f32,
    height: f32,
    density: f32,
}

#[derive(Default)]
struct State {
    app: String,
    /// The lock screen asks for a PIN or the like, as of the last claim.
    locked: bool,
    /// How wide and high the screen is as the phone is held now, once it said so.
    size: Option<(f32, f32)>,
    busy: bool,
    /// Since when the phone has not answered, as a frozen one still looks connected.
    silent: Option<Instant>,
    misses: u32,
    /// When it last answered.
    seen: Option<Instant>,
    /// Another emulator has its port now, so nothing may be sent there.
    replaced: bool,
    activity: Activity,
    notes: Notes,
    look: Look,
    claim: Option<Claim>,
}

impl State {
    fn miss(&mut self) {
        self.silent.get_or_insert_with(Instant::now);
        self.misses += 1;
    }
}

/// The last numbered list of the screen that an agent was given.
#[derive(Default)]
struct Look {
    number: u64,
    /// Where each line is, its name, and whether it is a text field.
    targets: Vec<((f32, f32), String, bool)>,
    /// Cleared by anything that may show another screen.
    holds: bool,
    /// The text field that was touched last, as long as nothing else was done.
    /// The keyboard it brings up can move every line, but it takes what is typed.
    tapped: Option<usize>,
    /// The lines as they were given.
    text: String,
    /// When something was done since that should show something else.
    moved: Option<Instant>,
}

/// One agent has the phone to itself until this ends.
struct Claim {
    agent: String,
    length: Duration,
    until: Instant,
    /// Its agent has the phone do something now, which can outlast `until`.
    working: bool,
}

impl Claim {
    fn holds(&self) -> bool {
        self.working || self.until > Instant::now()
    }

    /// What its agent asked for is over, so its time starts again.
    fn rest(&mut self) {
        if std::mem::take(&mut self.working) {
            self.until = Instant::now() + self.length;
        }
    }
}

#[derive(Debug, Default)]
enum Stage {
    #[default]
    On,
    /// It was asked to close, and starts again when it has. `fresh` leaves its
    /// saved state out.
    Closing {
        since: Instant,
        fresh: bool,
    },
    Starting(Instant),
    /// Surface could not bring it back, and why.
    Stopped(String),
}

#[derive(Default)]
struct Power {
    stage: Stage,
    missing: Option<Instant>,
    starts: Vec<Instant>,
    program: Option<Child>,
}

pub struct Phone {
    serial: String,
    adb: Adb,
    info: Info,
    /// None for a real phone, which Surface cannot start.
    emulator: Option<Emulator>,
    power: Mutex<Power>,
    /// Held for a whole action, so two agents cannot mix their touches.
    turn: Mutex<()>,
    state: Mutex<State>,
    slim: Mutex<Slim>,
    still: Mutex<still::Still>,
    stats: Mutex<Stats>,
    failures: failure::Failures,
    /// One shell for touches and one to look around, so neither waits for the other.
    hands: Mutex<Shell>,
    eyes: Mutex<Shell>,
    reader: Mutex<Reader>,
    /// iOS uses the same claims, notes and action log as Android.
    sim: Option<Box<dyn ios::IosDevice>>,
}

fn late(limit: Duration) -> String {
    format!("the phone did not answer within {} s", limit.as_secs())
}

/// A bug in one request must not lock everyone else out.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The phone was asked, and has no such app with a screen of its own.
fn missing(app: &str) -> String {
    format!("{app} is not installed on this phone")
}

impl Phone {
    /// `far` is the name of one that runs elsewhere, where this computer cannot
    /// start or close its emulator.
    fn connect(
        adb: &Adb,
        serial: &str,
        far: Option<String>,
        store: Option<&PathBuf>,
    ) -> Result<Self, String> {
        let ask = "getprop sys.boot_completed; getprop ro.boot.qemu.avd_name; getprop ro.product.model; getprop ro.build.version.release; wm size; wm density";
        let out = adb.shell(serial, ask, QUICK)?;
        let lines: Vec<&str> = out.lines().map(str::trim).collect();
        if lines.first() != Some(&"1") {
            return Err(BOOTING.into());
        }
        let text = |index: usize| lines.get(index).unwrap_or(&"").to_string();
        // An override, when there is one, comes after the physical value.
        let last = |name: &str| {
            lines
                .iter()
                .rev()
                .find(|line| line.contains(name))
                .and_then(|line| line.rsplit(' ').next())
                .unwrap_or("")
        };
        let (width, height) = last(" size:").split_once('x').unwrap_or(("1080", "2400"));
        let name = if let Some(far) = &far {
            far.replace('_', " ")
        } else if text(1).is_empty() {
            text(2)
        } else {
            text(1).replace('_', " ")
        };
        // An emulator's serial is only its port, so its own name tells it apart.
        let key = if let Some(far) = &far {
            format!("cloud-{far}")
        } else if text(1).is_empty() {
            serial.to_string()
        } else {
            format!("emulator-{}", text(1))
        };
        let key: String = key
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || "-_.".contains(ch) {
                    ch
                } else {
                    '_'
                }
            })
            .collect();
        let notes = Notes::open(store.map(|dir| dir.join(format!("{key}.json"))))?;
        let output = store.map(|dir| dir.join(format!("{key}.start.log")));
        Ok(Self {
            serial: serial.into(),
            // A stock dm2q has an emulator serial but no SDK console or AVD.
            emulator: if far.is_some() || text(1).is_empty() && text(2) == samsung::MODEL {
                None
            } else {
                Emulator::find(adb, serial, &text(1), output)
            },
            power: Mutex::default(),
            adb: adb.clone(),
            info: Info {
                name,
                model: text(2),
                android: text(3),
                width: width.parse().unwrap_or(1080.0),
                height: height.parse().unwrap_or(2400.0),
                density: last(" density:").parse::<f32>().unwrap_or(160.0) / 160.0,
            },
            turn: Mutex::new(()),
            state: Mutex::new(State {
                notes,
                ..State::default()
            }),
            slim: Mutex::default(),
            still: Mutex::default(),
            stats: Mutex::default(),
            failures: Mutex::default(),
            hands: Mutex::default(),
            eyes: Mutex::default(),
            reader: Mutex::default(),
            sim: None,
        })
    }

    fn ios(
        adb: &Adb,
        serial: String,
        name: String,
        sim: Box<dyn ios::IosDevice>,
        store: Option<&PathBuf>,
    ) -> Result<Self, String> {
        let (width, height, scale) = sim.size()?;
        let notes = Notes::open(store.map(|dir| dir.join(format!("ios-{serial}.json"))))?;
        Ok(Self {
            serial,
            emulator: None,
            power: Mutex::default(),
            adb: adb.clone(),
            info: Info {
                name,
                model: sim.model().into(),
                android: String::new(),
                width,
                height,
                density: scale,
            },
            turn: Mutex::new(()),
            state: Mutex::new(State {
                notes,
                ..State::default()
            }),
            slim: Mutex::default(),
            still: Mutex::default(),
            stats: Mutex::default(),
            failures: Mutex::default(),
            hands: Mutex::default(),
            eyes: Mutex::default(),
            reader: Mutex::default(),
            sim: Some(sim),
        })
    }

    fn shell(&self, line: &str) -> Result<String, String> {
        self.adb.shell(&self.serial, line, QUICK)
    }

    /// Like `shell`, in a shell that stays open. `again` is for what does no harm
    /// when it is done twice.
    fn quick(
        &self,
        shell: &Mutex<Shell>,
        line: &str,
        limit: Duration,
        again: bool,
    ) -> Result<String, String> {
        let out = lock(shell).run(&self.adb, &self.serial, line, limit);
        match out {
            Ok(out) => out,
            Err(Fail::Unopened) => self.adb.shell(&self.serial, line, limit),
            Err(Fail::Closed) if again => self.adb.shell(&self.serial, line, limit),
            Err(Fail::Closed) => Err(
                "the connection to the phone broke, look at the screen before you try again".into(),
            ),
            Err(Fail::Late) => Err(late(limit)),
            // Only the reader looks for windows.
            Err(Fail::Nothing) => Err("nothing is in front on the phone".into()),
        }
    }

    /// Turn a dark screen on and put a lock screen without a code aside. Touches
    /// on a sleeping phone go nowhere, and Android calls them done all the same.
    /// With a code, Android then asks for it, which an agent leaves to a person.
    fn wake_screen(&self) {
        if let Some(phone) = &self.sim {
            let locked = phone.unlock().is_err();
            lock(&self.state).locked = locked;
            return;
        }
        // Then until an app is in front, which takes a slow phone seconds. The
        // lock screen has no app in its name. One with a PIN or the like is for a
        // person, so nothing is waited for there.
        let ask = "w=; dumpsys power | grep -q mWakefulness=Awake || { input keyevent WAKEUP; w=1; }; dumpsys window | grep -q isKeyguardShowing=true && w=2; if [ \"$w\" ] && dumpsys trust | grep '(current)' | grep -q deviceLocked=1; then echo locked; w=; fi; [ \"$w\" = 2 ] && wm dismiss-keyguard; i=0; while [ \"$w\" ] && [ $i -lt 50 ]; do dumpsys window displays | grep mCurrentFocus | grep -q / && break; i=$((i+1)); sleep 0.1; done; true";
        let out = self.quick(&self.eyes, ask, SLOW, true);
        lock(&self.state).locked = out.is_ok_and(|out| out.contains("locked"));
    }

    /// Send a touch, a key or text.
    fn hand(&self, line: &str) -> Result<String, String> {
        self.quick(&self.hands, line, QUICK, false)
    }

    /// Wait until what an action started is on the screen, and see which app it is.
    fn settle(&self) {
        if self.sim.is_some() {
            // XCUITest returns when the touch is made, before iOS has moved.
            sleep(Duration::from_millis(350));
            self.see_app();
            return;
        }
        let began = Instant::now();
        sleep(Duration::from_millis(60));
        loop {
            if !lock(&self.reader).rest() {
                sleep(Duration::from_millis(190));
            }
            if !self.see_app() || began.elapsed() > SWITCH_LIMIT {
                return;
            }
            while self.see_app() && began.elapsed() < SWITCH_LIMIT {
                sleep(Duration::from_millis(30));
            }
        }
    }

    fn is_dm2q(&self) -> bool {
        self.info.model == samsung::MODEL
            && self.serial.starts_with("emulator-")
            && self.emulator.is_none()
    }

    /// Touches, the picture and the layers all follow the phone when it turns.
    fn size(&self) -> (f32, f32) {
        self.size_in(&lock(&self.state))
    }

    fn size_in(&self, state: &State) -> (f32, f32) {
        state.size.unwrap_or((self.info.width, self.info.height))
    }

    /// See which app is in front. True while the phone is still switching to it.
    fn see_app(&self) -> bool {
        if let Some(sim) = &self.sim {
            let front = sim.front();
            let mut state = lock(&self.state);
            match front {
                Ok(app) => {
                    state.silent = None;
                    state.misses = 0;
                    state.app = app;
                }
                Err(_) => state.miss(),
            }
            return false;
        }
        let ask = "head -3 /proc/meminfo; cat /proc/loadavg; dumpsys window displays | grep -E 'mCurrentFocus|mFocusedApp| cur='; echo \"avd=$(getprop ro.boot.qemu.avd_name)\"";
        // dm2q parks its CPUs during slow external disk I/O. Give the
        // foreground query the same allowance as other ADB commands.
        let limit = if self.is_dm2q() { QUICK } else { PROBE };
        let seen = self.quick(&self.eyes, ask, limit, true);
        let Ok(out) = seen else {
            lock(&self.state).miss();
            return false;
        };
        {
            let mut stats = lock(&self.stats);
            stats.memory = host::meminfo(&out);
            stats.load = out
                .lines()
                .nth(3)
                .and_then(|line| line.split(' ').next()?.parse().ok());
        }
        let mut state = lock(&self.state);
        if let Some(emulator) = &self.emulator {
            let name = out.lines().find_map(|line| line.strip_prefix("avd="));
            let name = name.unwrap_or("").trim();
            if !name.is_empty() && name != emulator.name {
                state.replaced = true;
                return false;
            }
        }
        state.silent = None;
        state.misses = 0;
        state.seen = Some(Instant::now());
        if let Some(app) = focused_app(&out) {
            state.app = app;
        }
        if let Some(size) = turned_size(&out) {
            state.size = Some(size);
        }
        switching(&out)
    }

    /// Close a phone that has stopped answering, so it can start again.
    fn check_frozen(&self) {
        let frozen = {
            let state = lock(&self.state);
            state.misses >= FROZEN_MISSES && state.silent.is_some_and(|at| at.elapsed() >= FROZEN)
        };
        let restarts = self
            .emulator
            .as_ref()
            .is_some_and(|emulator| !emulator.is_throwaway());
        if !frozen || !restarts || !matches!(lock(&self.power).stage, Stage::On) {
            return;
        }
        lock(&self.stats).freezes += 1;
        lock(&self.state).activity.cursor = None;
        self.record("Phone froze", false, "It stopped answering");
        let _ = self.cycle(true);
    }

    /// Close the phone and start it again.
    fn cycle(&self, fresh: bool) -> Result<(), String> {
        if self.emulator.is_none() {
            return Err("Surface can only restart an emulated phone".into());
        }
        self.check_port()?;
        {
            let mut power = lock(&self.power);
            if !matches!(power.stage, Stage::On) {
                return Ok(());
            }
            power.missing = None;
            power.stage = Stage::Closing {
                since: Instant::now(),
                fresh,
            };
        }
        if !fresh {
            self.write_out(PROBE);
        }
        // An error here shows as the phone not closing in time.
        let _ = self.close(PROBE);
        Ok(())
    }

    /// An error when another emulator took the port of this one.
    fn check_port(&self) -> Result<(), String> {
        let another = self
            .emulator
            .as_ref()
            .is_some_and(|emulator| emulator.on_port(&self.adb, &self.serial) == OnPort::Another);
        if another {
            lock(&self.state).replaced = true;
            return Err(REPLACED.into());
        }
        Ok(())
    }

    /// Ask the emulator to close, and never the one that took its port.
    fn close(&self, limit: Duration) -> Result<(), String> {
        self.check_port()?;
        self.adb.console(&self.serial, "kill", limit).map(drop)
    }

    /// The Android that lite phones are made from is built not to draw, which
    /// leaves its pictures and video black. Apps opened after this draw.
    fn draw_screen(&self) {
        let ask = "[ \"$(getprop debug.hwui.drawing_enabled)\" = 0 ] && su 0 setprop debug.hwui.drawing_enabled 1";
        let _ = self.adb.shell(&self.serial, ask, PROBE);
    }

    /// A phone that keeps no saved state closes like one that lost power, and
    /// what it wrote in its last seconds is gone unless it is written out first.
    fn write_out(&self, limit: Duration) {
        let _ = self.adb.shell(&self.serial, "sync", limit);
    }

    /// Turn the phone off. It keeps its apps and data.
    pub fn stop(&self) -> Result<(), String> {
        if self.emulator.is_none() {
            return Err("Surface can only turn off an emulated phone".into());
        }
        self.check_ready()?;
        self.write_out(QUICK);
        self.close(QUICK)
    }

    /// Start a phone that was asked to close, once it has.
    fn closing(&self, power: &mut Power, emulator: &Emulator, since: Instant, fresh: bool) {
        if !emulator.is_locked() {
            let closed = power.missing.get_or_insert_with(Instant::now);
            if closed.elapsed() >= CLOSED {
                self.start(power, emulator, fresh);
            }
            return;
        }
        if since.elapsed() < CLOSE_LIMIT {
            return;
        }
        if let Some(mut program) = power.program.take() {
            let _ = program.kill();
            let _ = program.wait();
            return self.start(power, emulator, fresh);
        }
        let reason = "It did not close when asked. Close the emulator yourself, then start it";
        self.record("Phone stays off", false, reason);
        power.stage = Stage::Stopped(reason.into());
    }

    /// An error while the phone is off says so at once, rather than waiting for it.
    fn check_on(&self) -> Result<(), String> {
        if lock(&self.state).replaced {
            return Err(REPLACED.into());
        }
        match &lock(&self.power).stage {
            Stage::On => {}
            Stage::Starting(_) | Stage::Closing { .. } => {
                return Err("the phone is starting again, try again in half a minute".into())
            }
            Stage::Stopped(reason) => return Err(format!("the phone has stopped: {reason}")),
        }
        match lock(&self.state).silent {
            Some(since) => Err(format!(
                "the phone has not answered for {} s, try again in a moment",
                since.elapsed().as_secs()
            )),
            None => Ok(()),
        }
    }

    /// Like `check_on`, but asks again after a single missed check, which a busy
    /// computer or another phone that starts can cause. An emulator that was not
    /// heard for a moment is asked too, as another can be on its port by now.
    fn check_ready(&self) -> Result<(), String> {
        if matches!(lock(&self.power).stage, Stage::On) {
            let unheard = {
                let state = lock(&self.state);
                let recent = state.seen.is_some_and(|at| at.elapsed() < HEARD);
                self.emulator.is_some() && state.misses == 0 && !recent
            };
            if unheard {
                self.see_app();
            }
            let missed = lock(&self.state).misses == 1;
            if missed {
                self.see_app();
            }
        }
        self.check_on()
    }

    /// `adb` does not list this phone. Starts it again after a crash, and returns
    /// false when it should leave the list: it was unplugged or closed.
    fn gone(&self) -> bool {
        let Some(emulator) = &self.emulator else {
            return false;
        };
        let mut power = lock(&self.power);
        let locked = emulator.is_locked();
        match power.stage {
            Stage::On if !locked => false,
            Stage::On => {
                lock(&self.state).miss();
                let since = *power.missing.get_or_insert_with(Instant::now);
                if since.elapsed() >= REALLY_GONE {
                    match emulator.on_port(&self.adb, &self.serial) {
                        OnPort::This => {
                            drop(power);
                            self.check_frozen();
                            return true;
                        }
                        // It cannot start again on a port that is taken.
                        OnPort::Another => {
                            lock(&self.state).replaced = true;
                            return false;
                        }
                        OnPort::Nobody => {}
                    }
                    lock(&self.stats).crashes += 1;
                    if emulator.is_throwaway() {
                        return false;
                    }
                    lock(&self.state).activity.cursor = None;
                    self.record("Phone crashed", false, "");
                    self.start(&mut power, emulator, false);
                }
                true
            }
            Stage::Closing { since, fresh } => {
                self.closing(&mut power, emulator, since, fresh);
                true
            }
            Stage::Starting(since) => {
                let ended = power
                    .program
                    .as_mut()
                    .and_then(|program| program.try_wait().ok().flatten());
                match ended {
                    // Somebody closed it while it was starting.
                    Some(status) if status.success() && !locked => false,
                    None if since.elapsed() < START_LIMIT => true,
                    _ => {
                        self.start_failed(&mut power, emulator);
                        true
                    }
                }
            }
            Stage::Stopped(_) => true,
        }
    }

    /// `adb` lists this phone. Returns whether it can be used, or an error when
    /// another phone has taken its place.
    fn here(&self) -> Result<bool, ()> {
        let Some(emulator) = &self.emulator else {
            return Ok(true);
        };
        let since = {
            let mut power = lock(&self.power);
            if let Stage::Closing { since, fresh } = power.stage {
                self.closing(&mut power, emulator, since, fresh);
                return Ok(false);
            }
            power.missing = None;
            match power.stage {
                Stage::On => return Ok(true),
                Stage::Starting(since) => Some(since),
                _ => None,
            }
        };
        let ask = "getprop sys.boot_completed; getprop ro.boot.qemu.avd_name";
        let out = self.adb.shell(&self.serial, ask, PROBE).unwrap_or_default();
        let mut lines = out.lines().map(str::trim);
        let (booted, name) = (lines.next() == Some("1"), lines.next().unwrap_or(""));
        if !name.is_empty() && name != emulator.name {
            return Err(());
        }
        if !booted {
            if since.is_some_and(|since| since.elapsed() >= START_LIMIT) {
                self.start_failed(&mut lock(&self.power), emulator);
            }
            return Ok(false);
        }
        lock(&self.power).stage = Stage::On;
        lock(&self.stats).back_after = since.map(|since| since.elapsed());
        self.draw_screen();
        let app = {
            let mut state = lock(&self.state);
            state.silent = None;
            state.misses = 0;
            state.replaced = false;
            state.look.holds = false;
            state.look.tapped = None;
            state.app.clone()
        };
        let took = since.map(|since| format!("started in {} s", since.elapsed().as_secs()));
        self.record("Phone is back", true, &took.unwrap_or_default());
        // Put the app back in front, as whoever used it expects it there.
        if !app.is_empty() {
            let _ = self.launch(&app);
        }
        Ok(true)
    }

    fn start(&self, power: &mut Power, emulator: &Emulator, fresh: bool) {
        power.missing = None;
        if let Some(mut crashed) = power.program.take() {
            let _ = crashed.try_wait();
        }
        power.starts.retain(|at| at.elapsed() < STARTS_WITHIN);
        let result = if power.starts.len() < STARTS {
            power.starts.push(Instant::now());
            emulator.start(fresh, None)
        } else {
            Err(format!(
                "It did not stay on after {STARTS} restarts in 10 minutes"
            ))
        };
        power.stage = match result {
            Ok(program) => {
                power.program = Some(program);
                Stage::Starting(Instant::now())
            }
            Err(reason) => {
                self.record("Phone stays off", false, &reason);
                Stage::Stopped(reason)
            }
        };
    }

    fn start_failed(&self, power: &mut Power, emulator: &Emulator) {
        // A stuck one would keep the next from starting. When ours has ended, the
        // one that runs is somebody else's, and stays.
        if let Some(mut program) = power.program.take() {
            if matches!(program.try_wait(), Ok(None)) {
                // It is ended right after, so it gets no long time to answer.
                let _ = self.close(PROBE);
                let _ = program.kill();
                let _ = program.wait();
            }
        }
        let reason = emulator
            .complaint()
            .unwrap_or_else(|| "It did not start".into());
        self.record("Starting the phone", false, &reason);
        self.start(power, emulator, false);
        if let Stage::Stopped(why) = &mut power.stage {
            *why = format!("{why}. {reason}");
        }
    }

    /// Start a stopped phone again because somebody asked.
    pub fn restart(&self) -> Result<Value, String> {
        {
            let mut power = lock(&self.power);
            match (&power.stage, &self.emulator) {
                (Stage::Stopped(_), Some(emulator)) => {
                    power.starts.clear();
                    self.start(&mut power, emulator, false);
                }
                (Stage::Starting(_) | Stage::Closing { .. }, _) => {}
                _ => return Err("the phone is running".into()),
            }
        }
        Ok(self.summary())
    }

    /// Something that happened to the phone, not something an agent did.
    fn record(&self, doing: &str, ok: bool, detail: &str) {
        lock(&self.state)
            .activity
            .push("Surface".into(), doing.into(), ok, detail.into());
    }

    pub fn summary(&self) -> Value {
        let (power, stopped) = match &lock(&self.power).stage {
            Stage::On => ("on", String::new()),
            Stage::Starting(_) | Stage::Closing { .. } => ("restarting", String::new()),
            Stage::Stopped(reason) => ("stopped", reason.clone()),
        };
        let (health, slim) = (lock(&self.stats).json(), lock(&self.slim).json());
        let state = lock(&self.state);
        let activity = &state.activity;
        let (width, height) = self.size_in(&state);
        json!({
            "power": power, "stopped": stopped, "health": health, "slim": slim,
            "emulated": self.emulator.is_some(), "claimed_by": state.claimed_by(),
            "id": self.serial, "name": self.info.name, "model": self.info.model, "android": self.info.android,
            "platform": if self.sim.is_some() { "ios" } else { "android" },
            "ios": self.sim.as_ref().map(|sim| sim.version()),
            "width": width, "height": height, "density": self.info.density,
            "app": state.app, "locked": state.locked, "agent": activity.agent, "actor": activity.actor,
            "doing": activity.doing, "failed": activity.failed, "busy": state.busy, "answering": power == "on" && state.silent.is_none(),
            "cursor": activity.cursor_json(),
            "idle_ms": activity.acted.map(|at| at.elapsed().as_millis() as u64),
            "actions": activity.count,
            "open_notes": state.notes.waiting(),
        })
    }

    pub fn screenshot(&self) -> Result<Vec<u8>, String> {
        self.check_ready()?;
        if let Some(sim) = &self.sim {
            return sim.screenshot();
        }
        let png = self.adb.bytes(&self.serial, "screencap -p", SLOW)?;
        if png.starts_with(b"\x89PNG") {
            return Ok(png);
        }
        Err(format!(
            "no picture: {}",
            clip(&String::from_utf8_lossy(&png), 200)
        ))
    }

    /// The live screen as raw H.264. Android ends a recording after three
    /// minutes, so the reader asks again when the stream stops.
    pub fn video(&self) -> Result<Child, String> {
        self.check_ready()?;
        if self.sim.is_some() {
            return Err("Use screenshot.png for iOS devices".into());
        }
        let (width, height) = self.size();
        let scale = (720.0 / width.min(height)).min(1.0);
        let even = |value: f32| (value * scale / 8.0).round() as u32 * 8;
        let line = format!(
            "screenrecord --output-format=h264 --bit-rate 6000000 --time-limit 175 --size {}x{} -",
            even(width),
            even(height)
        );
        self.adb.stream(&self.serial, &line)
    }

    pub fn layers(&self) -> Result<Layers, String> {
        self.check_ready()?;
        let began = Instant::now();
        if let Some(sim) = &self.sim {
            loop {
                let layers = sim.layers()?;
                // An app shows an empty window before what is in it.
                if !layers.is_empty() || began.elapsed() >= EMPTY_LIMIT {
                    lock(&self.stats).read(began.elapsed());
                    return Ok(layers);
                }
                sleep(Duration::from_millis(60));
            }
        }
        loop {
            let tree = lock(&self.reader).tree(&self.adb, &self.serial, QUICK);
            match tree.map(|tree| Layers::parse(&tree)) {
                // An app shows an empty window before what is in it.
                Ok(Ok(layers)) if layers.is_empty() && began.elapsed() < EMPTY_LIMIT => {
                    sleep(Duration::from_millis(60));
                }
                Ok(Ok(layers)) => {
                    lock(&self.stats).read(began.elapsed());
                    return Ok(layers);
                }
                Err(Fail::Late) => return Err(late(QUICK)),
                Err(Fail::Nothing) if began.elapsed() < WINDOW_LIMIT => {
                    sleep(Duration::from_millis(100));
                }
                // An app that never opened its window. Whoever looks can still
                // go home. Android's own tool could not say more: it cannot
                // read the screen while the reader is there.
                Err(Fail::Nothing) => {
                    lock(&self.stats).read(began.elapsed());
                    return Ok(Layers::default());
                }
                _ => break,
            }
        }
        // Android's own tool is slow, but there on every phone.
        let mut problem = String::new();
        // It refuses while something on the screen moves, so give it a few tries.
        for _ in 0..3 {
            let out = self
                .adb
                .bytes(&self.serial, "uiautomator dump /dev/tty", SLOW)?;
            match Layers::parse(&String::from_utf8_lossy(&out)) {
                Ok(layers) => {
                    lock(&self.stats).read(began.elapsed());
                    return Ok(layers);
                }
                Err(err) => problem = err,
            }
        }
        Err(problem)
    }

    /// The screen as a short numbered list. An agent acts on a line with
    /// `{"type": "tap", "n": 3, "look": 7}`.
    pub fn look(&self) -> Result<Value, String> {
        let (moved, before) = {
            let state = lock(&self.state);
            (
                state.look.moved,
                (!state.busy).then_some(state.activity.count),
            )
        };
        let mut layers = self.layers()?;
        let (mut targets, mut text) = layers.targets();
        // A slow phone still shows the screen from before a touch, at rest.
        while moved.is_some_and(|at| at.elapsed() < SAME_LIMIT)
            && text == lock(&self.state).look.text
        {
            sleep(Duration::from_millis(100));
            layers = self.layers()?;
            (targets, text) = layers.targets();
        }
        // The phone may have turned by itself. dm2q is slow to say so, and is
        // asked every few seconds anyway, or when a touch brought another app.
        let front = layers.all.first().map(|layer| layer.package.as_str());
        let changed = moved.is_some() && front != Some(lock(&self.state).app.as_str());
        if self.sim.is_none() && (!self.is_dm2q() || changed) {
            self.see_app();
        }
        let mut state = lock(&self.state);
        // Whatever was done while the screen was read may show another by now.
        let still = !state.busy && before == Some(state.activity.count);
        state.look = Look {
            number: state.look.number + 1,
            targets: targets
                .into_iter()
                .map(|layer| {
                    (
                        layers.spot(layer),
                        layers::short(&layers.name(layer)),
                        layer.role() == "textbox",
                    )
                })
                .collect(),
            holds: still,
            tapped: None,
            text: text.clone(),
            moved: state.look.moved.filter(|_| !still),
        };
        let (width, height) = self.size_in(&state);
        Ok(
            json!({"look": state.look.number, "app": state.app, "platform": if self.sim.is_some() { "ios" } else { "android" }, "width": width, "height": height, "screen": text}),
        )
    }

    /// Do one thing on the phone, as a finger would, or several in a row with
    /// `actions`. They stop at the first that fails. With `"then": "look"` the
    /// answer holds the screen that came of it.
    pub fn act(&self, value: &Value) -> Value {
        let _turn = lock(&self.turn);
        let mut out = match value.get("actions").and_then(Value::as_array) {
            None => self.act_once(value),
            Some(actions) if actions.is_empty() || actions.len() > 50 => {
                json!({"ok": false, "detail": "actions needs 1 to 50 of them", "done": 0})
            }
            Some(actions) => {
                let mut out = Value::Null;
                for (done, action) in actions.iter().enumerate() {
                    let mut action = action.clone();
                    for name in ["agent", "by"] {
                        if let (Some(who), Some(fields)) = (value.get(name), action.as_object_mut())
                        {
                            fields.insert(name.into(), who.clone());
                        }
                    }
                    out = self.act_once(&action);
                    let ok = out["ok"] == true;
                    out["done"] = json!(done + usize::from(ok));
                    if !ok {
                        break;
                    }
                }
                out
            }
        };
        if word(value, "then") == "look" {
            match self.look() {
                Ok(look) => out["look"] = look,
                Err(err) => out["look_failed"] = json!(err),
            }
        }
        out
    }

    /// Whether this phone takes an IPA rather than an APK.
    pub fn is_ios(&self) -> bool {
        self.sim.is_some()
    }

    /// The reports of apps that crashed on an iPhone, the newest first.
    pub fn crashes(&self) -> Result<Value, String> {
        self.iphone()?.crashes()
    }

    /// One of those reports, by its name.
    pub fn crash(&self, name: &str) -> Result<Value, String> {
        self.iphone()?.crash(name)
    }

    /// What an iPhone's apps and system write down while this waits.
    pub fn system_log(&self, value: &Value) -> Result<Value, String> {
        let seconds = value.get("seconds").and_then(Value::as_f64).unwrap_or(2.0);
        if !(0.1..=30.0).contains(&seconds) {
            return Err("seconds is 0.1 to 30".into());
        }
        self.iphone()?.system_log(seconds, word(value, "process"))
    }

    fn iphone(&self) -> Result<&dyn ios::IosDevice, String> {
        self.check_ready()?;
        self.sim
            .as_deref()
            .ok_or_else(|| "only an iPhone VM has these".into())
    }

    /// Put an app from this computer on the phone and open it. This is not an
    /// action, as one names no files of this computer. `value` says who asks.
    pub fn install(&self, app: &str, file: &Path, value: &Value) -> Value {
        let _turn = lock(&self.turn);
        self.run(value, || {
            let ipa = file.extension().is_some_and(|kind| kind == "ipa");
            if ipa != self.is_ios() {
                return Err(match ipa {
                    true => "an IPA needs an iPhone".into(),
                    false => "an APK needs an Android phone".into(),
                });
            }
            self.say(format!("Installing {app}"));
            if let Some(phone) = &self.sim {
                phone.install(file)?;
                return phone.launch(app).map_or_else(
                    |why| Err(format!("installed {app}, but it was not opened: {why}")),
                    |()| Ok(format!("installed and opened {app}")),
                );
            }
            let done = self.adb.install(&self.serial, file, INSTALL_LIMIT);
            done.map_err(|why| apk::refusal(&why))?;
            // A keyboard or a widget has nothing to open.
            self.launch(app).or_else(|why| match why == missing(app) {
                true => Ok(format!("installed {app}, which has no screen to open")),
                false => Err(format!("installed {app}, but it was not opened: {why}")),
            })
        })
    }

    /// Put a picture or a video in the phone's gallery. Like `install`, this is
    /// not an action. The name is one that `media` keeps files under.
    pub fn add_media(&self, name: &str, file: &Path, value: &Value) -> Value {
        let _turn = lock(&self.turn);
        self.run(value, || {
            self.say(format!("Adding {name}"));
            if let Some(phone) = &self.sim {
                return phone
                    .add_media(file)
                    .map(|()| format!("{name} is in Photos"));
            }
            let there = media::place(name);
            self.adb
                .push(&self.serial, file, &there, INSTALL_LIMIT)
                .map_err(|why| match why.contains("No space left") {
                    true => "the phone has too little space left".into(),
                    false => why,
                })?;
            let limit = Duration::from_secs(60);
            let said = self.adb.shell(&self.serial, &media::list(&there), limit)?;
            match said.contains("listed") {
                true => Ok(format!("{name} is in the gallery, in the album Surface")),
                false => Err(format!(
                    "{name} is on the phone at {there}, but Android did not add it to the gallery"
                )),
            }
        })
    }

    fn act_once(&self, value: &Value) -> Value {
        self.run(value, || self.perform(value))
    }

    /// Do something on the phone, if it is free, and write down how it went.
    fn run(&self, value: &Value, what: impl FnOnce() -> Result<String, String>) -> Value {
        let allowed = self
            .check_ready()
            .and_then(|()| lock(&self.state).check_claim(value));
        if let Err(detail) = allowed {
            return json!({"ok": false, "detail": detail, "app": "", "open_notes": self.summary()["open_notes"]});
        }
        {
            let mut state = lock(&self.state);
            state.activity.begin(value);
            state.busy = true;
        }
        let result = what();
        {
            let mut stats = lock(&self.stats);
            match result {
                Ok(_) => stats.worked += 1,
                Err(_) => stats.failed += 1,
            }
        }
        // Only these surely leave every line of the last look where it was.
        if !matches!(word(value, "type"), "wait" | "assert") {
            let mut state = lock(&self.state);
            let field = line(value)
                .filter(|_| result.is_ok() && word(value, "type") == "tap")
                .filter(|n| state.look.targets.get(n - 1).is_some_and(|to| to.2));
            state.look.holds = false;
            state.look.tapped = field;
            // What is typed is never in the lines, so it changes none of them, and
            // a field that is touched may well leave them as they were.
            if result.is_ok() && field.is_none() && word(value, "type") != "type" {
                state.look.moved = Some(Instant::now());
            }
        }
        if result.is_ok() {
            self.settle();
        }
        let mut state = lock(&self.state);
        let (ok, detail) = match &result {
            Ok(detail) => (true, detail.clone()),
            Err(detail) => (false, detail.clone()),
        };
        state.busy = false;
        if let Some(claim) = &mut state.claim {
            claim.rest();
        }
        state.activity.end(ok, &detail);
        let open = state.notes.waiting();
        json!({"ok": ok, "detail": detail, "app": state.app, "open_notes": open, "step": state.activity.count})
    }

    fn say(&self, doing: impl Into<String>) {
        lock(&self.state).activity.doing = doing.into();
    }

    /// A touch or key, timed apart from finding out where to touch.
    fn touch(&self, line: &str) -> Result<String, String> {
        let began = Instant::now();
        let out = self.hand(line)?;
        lock(&self.stats).touched(began.elapsed());
        Ok(out)
    }

    fn point(&self, at: (f32, f32)) {
        lock(&self.state).activity.cursor = Some(at);
    }

    fn perform(&self, value: &Value) -> Result<String, String> {
        let query = Query::read(value.get("query"));
        match word(value, "type") {
            "tap" => {
                let at = self.aim(value, &query, "Tapping")?;
                self.tap_at(at)?;
                Ok("tapped".into())
            }
            "long_press" => {
                let (x, y) = self.aim(value, &query, "Holding")?;
                match &self.sim {
                    Some(sim) => sim.press((x, y), 700)?,
                    None => {
                        drop(self.hand(&format!("input swipe {x:.0} {y:.0} {x:.0} {y:.0} 700"))?)
                    }
                }
                Ok("held".into())
            }
            "type" => self.type_text(value, &query),
            "swipe" => {
                self.say("Swiping");
                let (from, to) = (pair(value.get("from")), pair(value.get("to")));
                let (Some(from), Some(to)) = (from, to) else {
                    return Err("swipe needs from and to, each [x, y]".into());
                };
                let ms = value
                    .get("ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(300)
                    .clamp(50, 5000);
                if value.get("hold").and_then(Value::as_bool) != Some(true) {
                    self.swipe(from, to, ms)?;
                    return Ok("swiped".into());
                }
                // Held first, as an item of a list is before it is moved.
                if self.sim.is_some() {
                    return Err("only an Android phone can hold before it swipes".into());
                }
                self.point(from);
                self.hand(&format!(
                    "input draganddrop {:.0} {:.0} {:.0} {:.0} {ms}",
                    from.0, from.1, to.0, to.1
                ))?;
                self.point(to);
                Ok("dragged".into())
            }
            "scroll" => self.scroll(value, &query),
            "back" => self.key("Going back", "BACK"),
            "home" => self.key("Going to the home screen", "HOME"),
            "key" => match word(value, "key") {
                "enter" => self.key("Pressing Enter", "ENTER"),
                "delete" => self.key("Deleting", "DEL"),
                "recents" => self.key("Opening recent apps", "APP_SWITCH"),
                other => Err(format!("unknown key {other}: use enter, delete or recents")),
            },
            "open" => self.open(value),
            "look" => {
                Err("to look at the screen use GET look, or \"then\": \"look\" in an action".into())
            }
            "wait" if query.is_set() || value.get("until").is_some() => {
                self.wait_until(value, &query)
            }
            "wait" => {
                self.say("Waiting");
                sleep(Duration::from_millis(
                    value
                        .get("ms")
                        .and_then(Value::as_u64)
                        .unwrap_or(1000)
                        .min(10_000),
                ));
                Ok("waited".into())
            }
            "assert" => {
                self.say("Checking the screen");
                if !query.is_set() {
                    return Err("assert needs a query".into());
                }
                let layers = self.layers()?;
                let layer = layers
                    .find(&query)
                    .ok_or("nothing on the screen matches the query")?;
                self.point(layer.center());
                Ok(format!("found {}", layers::short(&layers.name(layer))))
            }
            other => match controls::step(value) {
                Some(step) => {
                    // Said first, so one that is refused is not logged under
                    // what the phone did before.
                    self.say("Changing the phone");
                    self.control(other, step?)
                }
                None => Err(format!("unknown action {other}")),
            },
        }
    }

    /// Wait until what the query finds is on the screen, or no longer is.
    fn wait_until(&self, value: &Value, query: &Query) -> Result<String, String> {
        if !query.is_set() {
            return Err("wait until needs a query".into());
        }
        let gone = match value.get("until").map(Value::as_str) {
            None | Some(Some("visible")) => false,
            Some(Some("gone")) => true,
            _ => return Err("until is visible or gone".into()),
        };
        let what = describe(query);
        self.say(match gone {
            true => format!("Waiting for {what} to go"),
            false => format!("Waiting for {what}"),
        });
        let given = value.get("ms").and_then(Value::as_u64);
        let limit = Duration::from_millis(given.unwrap_or(10_000).min(30_000));
        let began = Instant::now();
        loop {
            self.check_ready()?;
            let layers = self.layers();
            if let Ok(layers) = &layers {
                match layers.find(query) {
                    Some(layer) if !gone => {
                        self.point(layer.center());
                        return Ok(format!("found {}", layers::short(&layers.name(layer))));
                    }
                    // A window that is not there yet lists nothing at all, which
                    // does not tell that this one thing went away.
                    None if gone && !layers.is_empty() => return Ok(format!("{what} is gone")),
                    _ => {}
                }
            }
            if began.elapsed() >= limit {
                layers?;
                let seconds = limit.as_secs_f32();
                return Err(match gone {
                    true => format!("{what} was still there after {seconds} s"),
                    false => format!("{what} did not appear in {seconds} s"),
                });
            }
            sleep(WAIT_STEP.min(limit.saturating_sub(began.elapsed())));
        }
    }

    /// Change the phone itself rather than touch its screen: see `controls`.
    fn control(&self, action: &str, step: controls::Step) -> Result<String, String> {
        if self.sim.is_some() {
            return Err(format!("{action} requires an Android phone"));
        }
        self.say(step.doing);
        let out = if step.console {
            if !self.serial.starts_with("emulator-") {
                return Err("the place can only be set on an emulator so far".into());
            }
            self.adb.console(&self.serial, &step.line, QUICK)?
        } else {
            self.hand(&step.line)?
        };
        controls::check(action, &out).map(|()| step.done)
    }

    /// Where to touch: a line of the last look, what the query finds, or the
    /// given point.
    fn aim(&self, value: &Value, query: &Query, verb: &str) -> Result<(f32, f32), String> {
        if value.get("n").is_some() {
            let (at, name) = {
                let state = lock(&self.state);
                let given = value.get("look").and_then(Value::as_u64);
                if !state.look.holds || given.is_some_and(|given| given != state.look.number) {
                    return Err("the screen may have changed since that look, look again".into());
                }
                line(value)
                    .and_then(|n| state.look.targets.get(n - 1))
                    .map(|target| (target.0, target.1.clone()))
                    .ok_or("the last look has no such line")?
            };
            self.say(format!("{verb} {name}"));
            self.point(at);
            return Ok(at);
        }
        if query.is_set() {
            self.say(format!("Looking for {}", describe(query)));
            let layers = self.layers()?;
            let layer = layers
                .find(query)
                .ok_or("nothing on the screen matches the query")?;
            self.say(format!("{verb} {}", layers::short(&layers.name(layer))));
            let at = layers.spot(layer);
            self.point(at);
            return Ok(at);
        }
        let number = |name: &str| value.get(name).and_then(Value::as_f64).map(|n| n as f32);
        let (Some(x), Some(y)) = (number("x"), number("y")) else {
            return Err("needs a query, or x and y".into());
        };
        // Either side can be the long one, as the phone may just have turned.
        let (width, height) = self.size();
        let long = width.max(height);
        if !(0.0..=long).contains(&x) || !(0.0..=long).contains(&y) {
            return Err(format!("{x}, {y} is outside the screen"));
        }
        let target = clip(word(value, "name"), 48);
        self.say(if target.is_empty() {
            format!("{verb} the screen")
        } else {
            format!("{verb} {target}")
        });
        self.point((x, y));
        Ok((x, y))
    }

    /// The name of the line this action is about, when it is the text field that
    /// was touched just before and so has the focus.
    fn tapped(&self, value: &Value) -> Option<String> {
        let state = lock(&self.state);
        let given = value.get("look").and_then(Value::as_u64);
        let n = line(value).filter(|n| state.look.tapped == Some(*n))?;
        (given.is_none_or(|given| given == state.look.number))
            .then(|| state.look.targets[n - 1].1.clone())
    }

    /// Delete what the field with the focus holds. A field of several lines only
    /// goes to the end of one, so what follows is deleted as well. One that keeps
    /// something of its own, such as the $ of an amount, is left with that.
    fn empty(&self) -> Result<(), String> {
        let held = || {
            let layers = self.layers()?;
            let field = layers.all.iter().find(|layer| layer.focused);
            Ok::<_, String>(field.map_or(0, layers::Layer::held))
        };
        let mut left = held()?;
        for _ in 0..40 {
            let before = left;
            for (first, key) in [("MOVE_END ", "DEL "), ("", "FORWARD_DEL ")] {
                if left == 0 {
                    return Ok(());
                }
                let keys = key.repeat(left.min(500));
                self.hand(&format!("input keyevent {first}{keys}"))?;
                left = held()?;
            }
            if left >= before {
                return Ok(());
            }
        }
        Err("there is too much text in this field to replace it".into())
    }

    fn type_text(&self, value: &Value, query: &Query) -> Result<String, String> {
        let text = word(value, "text");
        if let Some(sim) = &self.sim {
            if let Some(name) = self.tapped(value) {
                self.say(format!("Typing in {name}"));
            } else if query.is_set() || value.get("n").is_some() {
                let at = self.aim(value, query, "Typing in")?;
                sim.tap(at)?;
                sleep(Duration::from_millis(400));
            } else {
                self.say("Typing");
            }
            if value.get("replace").and_then(Value::as_bool) == Some(true) {
                sim.clear()?;
            }
            let submit = value.get("submit").and_then(Value::as_bool) == Some(true);
            let began = Instant::now();
            sim.type_text(&format!("{text}{}", if submit { "\n" } else { "" }))?;
            lock(&self.stats).touched(began.elapsed());
            return Ok("typed".into());
        }
        if text.contains(char::is_control) {
            return Err("text cannot hold a new line or a tab, press the key instead".into());
        }
        if let Some(name) = self.tapped(value) {
            self.say(format!("Typing in {name}"));
        } else if query.is_set() || value.get("n").is_some() {
            self.aim(value, query, "Typing in")
                .and_then(|(x, y)| self.hand(&format!("input tap {x:.0} {y:.0}")))?;
            sleep(Duration::from_millis(400));
        } else {
            self.say("Typing");
        }
        if value.get("replace").and_then(Value::as_bool) == Some(true) {
            self.empty()?;
        }
        if text.is_ascii() {
            // `input text` reads %s as a space. A % before an s is sent on its own.
            for piece in text.split_inclusive('%') {
                if !piece.is_empty() {
                    self.touch(&format!("input text {}", quote(&piece.replace(' ', "%s"))))?;
                }
            }
        } else {
            self.insert(text)?;
        }
        if value.get("submit").and_then(Value::as_bool) == Some(true) {
            self.hand("input keyevent ENTER")?;
        }
        Ok("typed".into())
    }

    /// `input text` knows only what is on an English keyboard, so the reader puts
    /// anything else into the field with the focus.
    fn insert(&self, text: &str) -> Result<(), String> {
        let began = Instant::now();
        let done = lock(&self.reader).insert(&self.adb, &self.serial, text, QUICK);
        match done {
            Ok(done) => done?,
            Err(Fail::Unopened) => {
                return Err("this phone can only be typed plain English letters, digits and signs, as Surface's reader does not run on it".into())
            }
            Err(Fail::Late) => return Err(late(QUICK)),
            Err(_) => return Err("the phone stopped answering, so the text may or may not be in the field".into()),
        }
        lock(&self.stats).touched(began.elapsed());
        Ok(())
    }

    fn swipe(&self, from: (f32, f32), to: (f32, f32), ms: u64) -> Result<(), String> {
        self.point(from);
        if let Some(sim) = &self.sim {
            sim.swipe(from, to, ms)?;
            self.point(to);
            return Ok(());
        }
        self.hand(&format!(
            "input swipe {:.0} {:.0} {:.0} {:.0} {ms}",
            from.0, from.1, to.0, to.1
        ))?;
        self.point(to);
        Ok(())
    }

    /// `dy` is in pixels; a positive one shows what is further down.
    fn scroll(&self, value: &Value, query: &Query) -> Result<String, String> {
        let dy = value.get("dy").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        if dy == 0.0 {
            return Err("scroll needs dy, other than 0".into());
        }
        self.say(if dy > 0.0 {
            "Scrolling down"
        } else {
            "Scrolling up"
        });
        let given = |name: &str| value.get(name).and_then(Value::as_f64).map(|n| n as f32);
        let (width, height) = self.size();
        let (x, y, room) = if let (Some(x), Some(y)) = (given("x"), given("y")) {
            (x, y, height * 0.5)
        } else {
            let layers = self.layers()?;
            let found = if query.is_set() {
                layers.find(query)
            } else {
                largest_scroll(&layers)
            };
            if let Some(layer) = found {
                let (x, y) = layer.center();
                (x, y, layer.h * 0.7)
            } else if self.sim.is_some() && !query.is_set() {
                // The flat iOS accessibility tree can omit the scroll container.
                (width * 0.5, height * 0.5, height * 0.5)
            } else {
                return Err("nothing here scrolls".into());
            }
        };
        let move_by = dy.clamp(-room, room) * 0.5;
        let keep = |y: f32| y.clamp(1.0, height - 1.0);
        self.swipe((x, keep(y + move_by)), (x, keep(y - move_by)), 350)?;
        Ok("scrolled".into())
    }

    fn android_only(&self) -> Result<(), String> {
        match self.sim {
            Some(_) => Err("this requires an Android phone".into()),
            None => Ok(()),
        }
    }

    fn tap_at(&self, at: (f32, f32)) -> Result<(), String> {
        let began = Instant::now();
        match &self.sim {
            Some(sim) => sim.tap(at)?,
            None => drop(self.hand(&format!("input tap {:.0} {:.0}", at.0, at.1))?),
        }
        lock(&self.stats).touched(began.elapsed());
        Ok(())
    }

    fn key(&self, doing: &str, code: &str) -> Result<String, String> {
        self.say(doing);
        if let Some(sim) = &self.sim {
            match code {
                "BACK" => sim.back()?,
                "HOME" => sim.home()?,
                "ENTER" => sim.type_text("\n")?,
                "DEL" => sim.delete(1)?,
                _ => return Err("this key is unavailable on iOS".into()),
            }
            return Ok("pressed".into());
        }
        self.touch(&format!("input keyevent {code}"))?;
        Ok("pressed".into())
    }

    /// The package of the app with this name on the phone.
    fn find_app(&self, name: &str) -> Result<String, String> {
        let list = lock(&self.reader)
            .apps(&self.adb, &self.serial, QUICK)
            .map_err(|_| "the names of the apps cannot be read, use the package name")?;
        apps::find(&apps::parse(&list), name).map(str::to_string)
    }

    fn open(&self, value: &Value) -> Result<String, String> {
        let (app, url) = (word(value, "app"), word(value, "url"));
        if let Some(sim) = &self.sim {
            if !app.is_empty() {
                self.say(format!("Opening {app}"));
                sim.launch(app)?;
            } else if !url.is_empty() {
                self.say("Opening a link");
                sim.open_url(url)?;
            } else {
                return Err("open needs an app or a url".into());
            }
            return Ok("opened".into());
        }
        if !app.is_empty() {
            let start = |package: &str| {
                self.say(format!("Opening {}", app_name(package)));
                self.wake(package)?;
                self.launch(package)
            };
            // A package always has a dot. A name can have one too, as Booking.com.
            let missing = if app.contains('.') && !app.contains(' ') {
                match start(app) {
                    Err(why) => Some(why),
                    opened => return opened,
                }
            } else {
                None
            };
            return match self.find_app(app) {
                Ok(package) => start(&package),
                Err(why) => Err(missing.unwrap_or(why)),
            };
        }
        if url.is_empty() {
            return Err("open needs an app or a url".into());
        }
        self.say("Opening a link");
        let out = self.hand(&format!(
            "am start -a android.intent.action.VIEW -d {} 2>&1",
            quote(url)
        ))?;
        if out.contains("Error") {
            return Err("no app on this phone opens that link".into());
        }
        Ok("opened".into())
    }

    fn launch(&self, app: &str) -> Result<String, String> {
        // As the home screen does it. `monkey` finds more, but takes a second.
        let name = quote(app);
        let main = "-a android.intent.action.MAIN -c android.intent.category.LAUNCHER";
        let out = self.hand(&format!(
            "a=$(cmd package resolve-activity --brief {main} {name} 2>/dev/null | tail -n 1); case \"$a\" in {name}/*) am start -n \"$a\" {main} -f 0x10200000;; *) monkey -p {name} -c android.intent.category.LAUNCHER 1;; esac 2>&1; true"
        ))?;
        if out.contains("Events injected: 1") || out.contains("Starting:") && !out.contains("Error")
        {
            Ok(format!("opened {app}"))
        } else {
            Err(missing(app))
        }
    }

    /// What tells this phone from another that `adb` lists under the same serial,
    /// as an emulator's is only its port.
    fn identity(&self) -> String {
        match &self.emulator {
            Some(emulator) => emulator.name.clone(),
            None => format!("{} {}", self.serial, self.info.model),
        }
    }

    /// End an agent's claim. False when another agent has the phone.
    pub fn release(&self, agent: &str) -> bool {
        let mut state = lock(&self.state);
        let free = state
            .claimed_by()
            .is_none_or(|holder| holder == clip(agent, 60));
        if free {
            state.claim = None;
        }
        free
    }

    pub fn notes(&self) -> Value {
        lock(&self.state).notes.json()
    }

    pub fn add_note(&self, value: &Value) -> Result<Value, String> {
        let mut state = lock(&self.state);
        let app = state.app.clone();
        state.notes.add(value, &app)
    }

    /// Answer a note, or mark it as done.
    pub fn update_note(&self, id: u64, value: &Value) -> Result<Value, String> {
        lock(&self.state).notes.update(id, value)
    }
}

impl State {
    fn claimed_by(&self) -> Option<&str> {
        let claim = self.claim.as_ref()?;
        claim.holds().then_some(claim.agent.as_str())
    }

    /// A claim keeps other agents away. A person at the page may always step in.
    fn check_claim(&mut self, value: &Value) -> Result<(), String> {
        let person = word(value, "agent").is_empty() && !word(value, "by").is_empty();
        let Some(holder) = self.claimed_by().filter(|_| !person) else {
            return Ok(());
        };
        if holder != clip(word(value, "agent"), 60) {
            return Err(format!("{holder} has claimed this phone, claim another"));
        }
        if let Some(claim) = &mut self.claim {
            claim.until = Instant::now() + claim.length;
            claim.working = true;
        }
        Ok(())
    }
}

/// The line of a look that an action is about, from 1.
fn line(value: &Value) -> Option<usize> {
    let n = value.get("n")?.as_u64()?;
    usize::try_from(n).ok().filter(|n| *n > 0)
}

fn describe(query: &Query) -> String {
    let parts = [&query.label, &query.contains, &query.test_id, &query.role];
    clip(
        parts
            .into_iter()
            .find(|text| !text.is_empty())
            .map_or("", |text| text),
        48,
    )
}

fn largest_scroll(layers: &Layers) -> Option<&Layer> {
    layers
        .all
        .iter()
        .filter(|layer| layer.scrollable)
        .max_by(|a, b| (a.w * a.h).total_cmp(&(b.w * b.h)))
}

fn pair(value: Option<&Value>) -> Option<(f32, f32)> {
    let list = value?.as_array()?;
    Some((
        list.first()?.as_f64()? as f32,
        list.get(1)?.as_f64()? as f32,
    ))
}

/// The package in `mCurrentFocus=Window{a1 u0 org.chat/org.chat.Main}`.
fn focused_app(out: &str) -> Option<String> {
    let package = |line: &str| {
        let before = line.split_once('/')?.0;
        before
            .rsplit(' ')
            .next()
            .filter(|name| name.contains('.'))
            .map(str::to_string)
    };
    out.lines().find_map(package)
}

/// The size of the phone's own screen, which comes first, in the way it is turned:
/// `init=1080x2400 420dpi cur=2400x1080 app=2400x1080`.
fn turned_size(out: &str) -> Option<(f32, f32)> {
    let (_, after) = out.split_once(" cur=")?;
    let (width, height) = after.split_whitespace().next()?.split_once('x')?;
    let side = |text: &str| text.parse().ok().filter(|side: &f32| *side >= 1.0);
    Some((side(width)?, side(height)?))
}

/// An app was started and its screen is not there yet.
fn switching(out: &str) -> bool {
    let line = |name: &str| out.lines().find(|line| line.contains(name));
    let started = line("mFocusedApp=").and_then(focused_app);
    let shown = line("mCurrentFocus=");
    match (started, shown) {
        (Some(_), Some(shown)) if shown.contains("=null") => true,
        // A menu or the notifications have no app in their name.
        (Some(started), Some(shown)) => focused_app(shown).is_some_and(|app| app != started),
        _ => false,
    }
}

/// `org.telegram.messenger` reads as Telegram.
fn app_name(package: &str) -> String {
    let parts: Vec<&str> = package.split('.').collect();
    let common = |part: &&&str| {
        !matches!(
            **part,
            "com" | "org" | "net" | "io" | "android" | "google" | "apps"
        )
    };
    let name = parts.iter().find(common).unwrap_or(&package);
    let mut letters = name.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().collect::<String>() + letters.as_str())
        .unwrap_or_default()
}

/// Phones that start at the same moment. Each keeps several cores busy, and one
/// that gets none of them for long looks frozen.
fn most_at_once() -> usize {
    thread::available_parallelism().map_or(2, |cores| (cores.get() / 4).max(2))
}

/// All phones `adb` can see.
pub struct Phones {
    samsung: bool,
    adb: Adb,
    store: Option<PathBuf>,
    list: Mutex<BTreeMap<String, Arc<Phone>>>,
    /// The names of phones that run elsewhere, by serial. They are copies of one
    /// phone, so what they say of themselves does not tell them apart.
    far: Mutex<BTreeMap<String, String>>,
    /// The claims on phones that left the list, by `Phone::identity`, so that a
    /// lost connection does not hand a phone to another agent. Lock `list` first.
    away: Mutex<BTreeMap<String, Away>>,
    problem: Mutex<String>,
    asked: Mutex<Option<Instant>>,
    looked: Mutex<Option<Instant>>,
    /// Phones that Surface was asked to start and `adb` does not know yet.
    starting: Mutex<BTreeMap<String, Starting>>,
    /// Starts held back until the computer has memory for them, in the order
    /// they were asked for. Lock `starting` first when both are needed.
    waiting: Mutex<VecDeque<Waiting>>,
    /// When the phones that wait were last tried.
    tried: Mutex<Option<Instant>>,
    /// The memory left on the computer. Tests give their own.
    memory: MemoryLeft,
    /// The iOS Simulators to use, from `SURFACE_IOS_SIMULATORS`: see `simulator`.
    simulators: String,
    /// Phones that may start at the same moment.
    at_once: usize,
    ldplayer: Option<LdPlayer>,
    instances: Mutex<(Option<Instant>, Vec<ldplayer::Instance>)>,
    /// Held while a kept procedure is changed.
    procedures: Mutex<()>,
    /// The phones that a procedure runs on now.
    at_work: Mutex<BTreeSet<String>>,
    /// The iPhones that QEMU runs on this computer, from `SURFACE_IPHONES`: see
    /// `guest`. Or what is wrong with that setting.
    guests: Result<Vec<(String, guest::Guest)>, String>,
    ios_setup: Arc<Mutex<Value>>,
    #[cfg(unix)]
    vm_socket: Option<PathBuf>,
    /// The saved iPhone that may be started from here.
    #[cfg(unix)]
    iphone: Option<iphone::IPhone>,
}

type MemoryLeft = Box<dyn Fn(&Sdk) -> Option<Memory> + Send + Sync>;

/// What became of a request to start a phone.
#[derive(Debug, PartialEq)]
pub enum Start {
    Now,
    /// Held until the computer has memory for it, with what it waits for.
    Waiting(String),
}

/// A start that is held back.
struct Waiting {
    name: String,
    how: How,
    slim: bool,
    why: String,
    /// Why it could not be started when its turn came. It then waits no more.
    failed: Option<String>,
}

/// A claim whose phone is not on the list now.
struct Away {
    serial: String,
    claim: Claim,
}

struct Starting {
    program: Child,
    since: Instant,
    slim: bool,
    how: How,
    /// The memory it will take, which is not its own yet while it starts.
    room_mb: u64,
    /// Since when `adb` knows it while it answers nothing.
    silent: Option<Instant>,
    failed: Option<String>,
}

impl Phones {
    /// `store` is the folder where notes are kept.
    pub fn new(adb: Adb, store: Option<PathBuf>) -> Self {
        Self {
            samsung: false,
            adb,
            store,
            list: Mutex::new(BTreeMap::new()),
            far: Mutex::default(),
            away: Mutex::default(),
            problem: Mutex::new(String::new()),
            asked: Mutex::new(None),
            looked: Mutex::new(None),
            starting: Mutex::default(),
            waiting: Mutex::default(),
            tried: Mutex::new(None),
            memory: Box::new(Sdk::memory),
            at_once: most_at_once(),
            ios_setup: ios::setup_progress(),
            ldplayer: LdPlayer::find(),
            instances: Mutex::default(),
            procedures: Mutex::default(),
            at_work: Mutex::default(),
            simulators: std::env::var("SURFACE_IOS_SIMULATORS").unwrap_or_default(),
            guests: guest::named(&std::env::var("SURFACE_IPHONES").unwrap_or_default()),
            #[cfg(unix)]
            vm_socket: std::env::var_os("SURFACE_IOS_VM_SOCKET")
                .filter(|s| !s.is_empty())
                .map(PathBuf::from),
            #[cfg(unix)]
            iphone: None,
        }
    }

    #[cfg(unix)]
    pub fn with_iphone(mut self, iphone: iphone::IPhone) -> Self {
        self.vm_socket = Some(iphone.socket());
        self.iphone = Some(iphone);
        self
    }

    fn has_iphone(&self) -> bool {
        #[cfg(unix)]
        return self.iphone.is_some();
        #[cfg(not(unix))]
        false
    }

    /// Only the local CLI and server opt in to the registered macOS job.
    pub fn with_samsung(mut self) -> Self {
        self.samsung = samsung::enabled(self.adb.program());
        self
    }

    /// Give the phone at this address a name of its own, before it is connected.
    pub fn call(&self, serial: &str, name: &str) {
        lock(&self.far).insert(serial.into(), name.into());
    }

    pub fn is_samsung(&self, name: &str) -> bool {
        self.samsung && name == samsung::MODEL
    }

    pub fn start_samsung(&self) -> Result<(), String> {
        if self.samsung {
            samsung::start()?;
        }
        Ok(())
    }

    fn output(&self, name: &str) -> Option<PathBuf> {
        let file = format!("emulator-{name}.start.log");
        self.store.as_ref().map(|dir| dir.join(file))
    }

    /// The phones made on this computer, and the memory left for another.
    pub fn computer(&self) -> Result<Value, String> {
        let mut computer = match self.sdk_computer() {
            Ok(value) => value,
            Err(reason) if self.samsung || self.has_iphone() || self.ldplayer.is_some() => {
                json!({"phones": [], "sdk_problem": reason})
            }
            Err(reason) => return Err(reason),
        };
        for one in self.instances() {
            let listed = one.serials().iter().any(|id| self.get(id).is_some());
            let state = match one.on {
                true if listed => "on",
                true => "starting",
                false => "off",
            };
            let phones = computer["phones"].as_array_mut().unwrap();
            phones.push(
                json!({"name": one.title, "state": state, "lite": false, "ldplayer": one.index}),
            );
        }
        if self.samsung {
            let state = if self.named(samsung::MODEL).is_some() {
                "on"
            } else if samsung::running() {
                "starting"
            } else {
                "off"
            };
            let phones = computer["phones"].as_array_mut().unwrap();
            phones.retain(|p| p["name"] != samsung::MODEL);
            phones.insert(
                0,
                json!({"name": samsung::MODEL, "state": state, "lite": false}),
            );
        }
        #[cfg(unix)]
        if let Some(iphone) = &self.iphone {
            let (state, problem) = match iphone.status() {
                Ok(now) => (now["state"].clone(), now["problem"].clone()),
                Err(why) => (Value::Null, why.into()),
            };
            let state = match state.as_str() {
                _ if self.named(&iphone.name).is_some() => "on",
                Some("starting" | "connecting") => "starting",
                _ => "off",
            };
            let phones = computer["phones"].as_array_mut().unwrap();
            phones.insert(
                0,
                json!({"name": iphone.name, "state": state, "problem": problem, "lite": false}),
            );
        }
        Ok(computer)
    }

    fn sdk_computer(&self) -> Result<Value, String> {
        let sdk = Sdk::find(self.adb.program())?;
        let is_lite = sdk.is_lite();
        let running: Vec<String> = lock(&self.list)
            .values()
            .filter_map(|phone| Some(phone.emulator.as_ref()?.name.clone()))
            .collect();
        self.check_starting();
        let starting = lock(&self.starting);
        let waiting = lock(&self.waiting);
        let mut names = sdk.phones()?;
        // One that waits to be made is not known to the emulator yet.
        for held in waiting.iter() {
            if !names.contains(&held.name) {
                names.push(held.name.clone());
            }
        }
        let phones: Vec<Value> = names
            .into_iter()
            .map(|name| {
                let start = starting.get(&name);
                let held = waiting.iter().find(|held| held.name == name);
                let waits = held.filter(|held| held.failed.is_none());
                let failed = start
                    .and_then(|start| start.failed.clone())
                    .or_else(|| held.and_then(|held| held.failed.clone()));
                let state = if running.contains(&name) {
                    "on"
                } else if waits.is_some() {
                    "waiting"
                } else if start.is_some_and(|start| start.failed.is_none()) {
                    "starting"
                } else {
                    "off"
                };
                let lite = is_lite(&name) || held.is_some_and(|held| held.how.lite);
                json!({"name": name, "state": state, "problem": failed, "lite": lite, "waiting": waits.map(|held| held.why.clone())})
            })
            .collect();
        let memory = (self.memory)(&sdk);
        Ok(json!({
            "phones": phones, "needs_mb": sdk::ROOM_MB, "small_needs_mb": sdk::SMALL_ROOM_MB, "lite_needs_mb": sdk::LITE_ROOM_MB,
            "free_mb": memory.map(|memory| memory.free_mb), "total_mb": memory.map(|memory| memory.total_mb),
        }))
    }

    /// Start an emulated phone by name, made first when there is none. It joins
    /// the list when it has started. One the computer has no memory for is held
    /// until it has, behind those that already wait. `force` starts it at once.
    pub fn start(&self, value: &Value) -> Result<Start, String> {
        let name = word(value, "name");
        let is = |field: &str| value.get(field).and_then(Value::as_bool) == Some(true);
        if self.is_samsung(name) {
            if is("once") {
                return Err("The saved Samsung phone cannot be used as a throwaway".into());
            }
            self.start_samsung()?;
            return Ok(Start::Now);
        }
        #[cfg(unix)]
        if let Some(iphone) = self.iphone.as_ref().filter(|iphone| iphone.name == name) {
            return iphone.start().map(|_| Start::Now);
        }
        if let Some(one) = self.instance(name) {
            return self.launch_instance(&one, is("force"));
        }
        // One that was just closed must not count as on.
        self.look();
        let running = lock(&self.list).values().any(|phone| {
            phone
                .emulator
                .as_ref()
                .is_some_and(|emulator| emulator.name == name)
        });
        self.check_starting();
        let mut starting = lock(&self.starting);
        if running
            || starting
                .get(name)
                .is_some_and(|start| start.failed.is_none())
        {
            return Err(format!("{name} is already on"));
        }
        let mut waiting = lock(&self.waiting);
        if waiting
            .iter()
            .any(|held| held.name == name && held.failed.is_none())
        {
            return Err(format!("{name} already waits"));
        }
        // Asked again after its turn failed.
        waiting.retain(|held| held.name != name);
        let how = How {
            window: is("window"),
            force: is("force"),
            // It has no saved state to come back frozen from. Its first start may
            // say nothing for minutes on a slow disk, and is left to go on.
            fresh: is("once"),
            small: is("small"),
            lite: is("lite"),
            once: is("once"),
        };
        let sdk = Sdk::find(self.adb.program())?;
        let plan = sdk.plan(name, how)?;
        // Behind those that already wait, so that none is passed over.
        let ahead = waiting
            .iter()
            .find(|held| held.failed.is_none())
            .filter(|_| !how.force);
        let why = match ahead {
            Some(first) => Some(format!("{} waits before it", first.name)),
            None => self.short(&sdk, plan, how, &starting),
        };
        if let Some(why) = why {
            waiting.push_back(Waiting {
                name: name.into(),
                how,
                slim: is("slim"),
                why: why.clone(),
                failed: None,
            });
            return Ok(Start::Waiting(why));
        }
        let program = sdk.launch(name, how, plan, self.output(name).as_deref())?;
        starting.insert(
            name.into(),
            Starting {
                program,
                since: Instant::now(),
                slim: is("slim"),
                how,
                room_mb: plan.room_mb(),
                silent: None,
                failed: None,
            },
        );
        Ok(Start::Now)
    }

    /// Why a start has to wait for memory, if it has to. What the phones that
    /// are still starting will take is not theirs yet, so it is kept apart for
    /// them and counts as taken.
    fn short(
        &self,
        sdk: &Sdk,
        plan: sdk::Plan,
        how: How,
        starting: &BTreeMap<String, Starting>,
    ) -> Option<String> {
        let booting = starting.values().filter(|one| one.failed.is_none());
        let booting = booting.count();
        if booting >= self.at_once && !how.force {
            return Some(format!(
                "{booting} phones are starting, and more at once would slow them all down"
            ));
        }
        let kept: u64 = starting
            .values()
            .filter(|start| start.failed.is_none())
            .map(|start| start.room_mb)
            .sum();
        let mut memory = (self.memory)(sdk)?;
        memory.free_mb = memory.free_mb.saturating_sub(kept);
        let why = short_of_memory(plan, how, Some(memory))?;
        if kept == 0 {
            return Some(why);
        }
        let kept = kept as f64 / 1024.0;
        Some(format!(
            "{why}. {kept:.1} GB of what is free is kept for phones that are still starting"
        ))
    }

    /// Start the phones that wait for memory, first come first served, as far
    /// as the memory now reaches. `watch` does it every few seconds.
    pub fn start_waiting(&self) {
        *lock(&self.tried) = Some(Instant::now());
        self.check_starting();
        let mut starting = lock(&self.starting);
        let mut waiting = lock(&self.waiting);
        let sdk = Sdk::find(self.adb.program());
        while let Some(at) = waiting.iter().position(|held| held.failed.is_none()) {
            let held = &mut waiting[at];
            let started = sdk.as_ref().map_err(String::clone).and_then(|sdk| {
                let plan = sdk.plan(&held.name, held.how)?;
                if let Some(why) = self.short(sdk, plan, held.how, &starting) {
                    return Ok(Err(why));
                }
                let output = self.output(&held.name);
                let program = sdk.launch(&held.name, held.how, plan, output.as_deref())?;
                Ok(Ok((program, plan.room_mb())))
            });
            match started {
                // The first still has to wait, and so do those behind it.
                Ok(Err(why)) => {
                    held.why = why;
                    return;
                }
                Err(why) => held.failed = Some(why),
                Ok(Ok((program, room_mb))) => {
                    let Some(held) = waiting.remove(at) else {
                        return;
                    };
                    starting.insert(
                        held.name,
                        Starting {
                            program,
                            since: Instant::now(),
                            slim: held.slim,
                            how: held.how,
                            room_mb,
                            silent: None,
                            failed: None,
                        },
                    );
                }
            }
        }
    }

    /// The phones of LDPlayer, as they were a few seconds ago.
    fn instances(&self) -> Vec<ldplayer::Instance> {
        let Some(player) = &self.ldplayer else {
            return Vec::new();
        };
        let mut known = lock(&self.instances);
        if known.0.is_none_or(|at| at.elapsed() >= LD_FRESH) {
            // One that does not answer now keeps what it said last.
            if let Ok(now) = player.instances() {
                known.1 = now;
            }
            known.0 = Some(Instant::now());
        }
        known.1.clone()
    }

    fn instance(&self, name: &str) -> Option<ldplayer::Instance> {
        self.instances().into_iter().find(|one| one.title == name)
    }

    fn launch_instance(&self, one: &ldplayer::Instance, force: bool) -> Result<Start, String> {
        let player = self.ldplayer.as_ref().ok_or("LDPlayer is gone")?;
        if one.on {
            return Err(format!("{} is already on", one.title));
        }
        let taken = one.serials().iter().find_map(|id| self.get(id));
        if let Some(other) = taken {
            return Err(format!(
                "{} needs the port that {} has now. Turn that off first",
                one.title, other.info.name
            ));
        }
        let free = host::memory(true).map(|memory| memory.free_mb);
        if let Some(free) = free.filter(|free| *free < sdk::ROOM_MB && !force) {
            return Err(format!(
                "this computer has {free} MB of memory free, and a phone needs about {}",
                sdk::ROOM_MB
            ));
        }
        player.launch(one.index)?;
        lock(&self.instances).0 = None;
        Ok(Start::Now)
    }

    /// Turn off a phone by its id or name, whichever program runs it.
    pub fn stop(&self, name: &str) -> Result<(), String> {
        let phone = self.named(name);
        let is = |one: &ldplayer::Instance| match &phone {
            Some(phone) => phone.emulator.is_none() && one.serials().contains(&phone.serial),
            None => one.title == name,
        };
        if let (Some(player), Some(one)) = (&self.ldplayer, self.instances().into_iter().find(is)) {
            if let Some(phone) = &phone {
                phone.write_out(QUICK);
            }
            player.quit(one.index)?;
            lock(&self.instances).0 = None;
            return Ok(());
        }
        phone.ok_or_else(|| format!("{name} is not on"))?.stop()
    }

    /// Copy a phone that is off, with its apps and data. Without a name for the
    /// copy it gets the first free one. Returns that name.
    pub fn copy(&self, from: &str, to: &str) -> Result<String, String> {
        if self.is_samsung(from) || self.is_samsung(to) {
            return Err("The saved Samsung phone cannot be copied".into());
        }
        #[cfg(unix)]
        if self
            .iphone
            .as_ref()
            .is_some_and(|iphone| iphone.name == from)
        {
            return Err("copy an iPhone with: surface ios copy".into());
        }
        if let (Some(player), Some(one)) = (&self.ldplayer, self.instance(from)) {
            if one.on {
                return Err(format!(
                    "turn {from} off first, its files change while it is on"
                ));
            }
            let taken = |name: &str| self.instances().iter().any(|one| one.title == name);
            let to = match to {
                "" => (2..10_000)
                    .map(|number| format!("{from}_{number}"))
                    .find(|name| !taken(name))
                    .ok_or_else(|| format!("{from} has too many copies"))?,
                to if taken(to) => return Err(format!("there is already a phone {to}")),
                to if to.starts_with('-') => return Err("a name cannot begin with a dash".into()),
                to => to.into(),
            };
            player.copy(one.index, &to)?;
            lock(&self.instances).0 = None;
            return Ok(to);
        }
        // Held while the files are copied, so that Surface starts neither.
        self.check_starting();
        let starting = lock(&self.starting);
        if starting
            .get(from)
            .is_some_and(|start| start.failed.is_none())
        {
            return Err(format!("{from} is starting, turn it off first"));
        }
        let sdk = Sdk::find(self.adb.program())?;
        let to = match to {
            "" => sdk.free_name(from)?,
            to => to.into(),
        };
        sdk.copy(from, &to).map(|()| to)
    }

    /// What a phone waits for, when its start is held back.
    pub fn waiting(&self, name: &str) -> Option<String> {
        lock(&self.waiting)
            .iter()
            .find(|held| held.name == name && held.failed.is_none())
            .map(|held| held.why.clone())
    }

    /// Take a phone out of the line of those that wait for memory.
    pub fn cancel(&self, name: &str) -> Result<(), String> {
        let mut waiting = lock(&self.waiting);
        let before = waiting.len();
        waiting.retain(|held| held.name != name);
        if waiting.len() == before {
            return Err(format!("{name} does not wait for memory"));
        }
        Ok(())
    }

    /// Why a phone that was being started gave up.
    pub fn start_problem(&self, name: &str) -> Option<String> {
        self.check_starting();
        let gave_up = lock(&self.starting)
            .get(name)
            .and_then(|start| start.failed.clone());
        gave_up.or_else(|| {
            let waiting = lock(&self.waiting);
            waiting
                .iter()
                .find(|held| held.name == name)?
                .failed
                .clone()
        })
    }

    /// A phone on the list by the name it was made with, the name shown, or its id.
    pub fn named(&self, name: &str) -> Option<Arc<Phone>> {
        lock(&self.list)
            .values()
            .find(|phone| {
                let made = phone
                    .emulator
                    .as_ref()
                    .map(|emulator| emulator.name.as_str());
                [made, Some(&phone.info.name), Some(&phone.serial)].contains(&Some(name))
            })
            .cloned()
    }

    /// Note which of the phones being started gave up.
    fn check_starting(&self) {
        for (name, start) in lock(&self.starting).iter_mut() {
            let ended = matches!(start.program.try_wait(), Ok(Some(_)));
            let limit = if start.how.once {
                FIRST_START_LIMIT
            } else {
                START_LIMIT * 2
            };
            if start.failed.is_some() {
                continue;
            }
            if ended {
                let said = self
                    .output(name)
                    .and_then(|path| emulator::last_complaint(&path));
                start.failed = Some(said.unwrap_or_else(|| "It did not start".into()));
            } else if start.since.elapsed() > limit {
                start.failed = Some(format!(
                    "It was not ready after {} minutes",
                    limit.as_secs() / 60
                ));
            }
        }
    }

    /// A phone can come back frozen from its saved state. It is then started once
    /// more without it. `booting` is set when it said that it is on its way.
    fn check_start(&self, serial: &str, booting: bool) {
        if lock(&self.starting).is_empty() || !serial.starts_with("emulator-") {
            return;
        }
        let name = self.adb.console(serial, "avd name", PROBE);
        let Some(name) = name
            .ok()
            .and_then(|out| Some(out.lines().next()?.trim().to_string()))
        else {
            return;
        };
        let frozen = |start: &mut Starting| {
            if booting {
                start.silent = None;
                return false;
            }
            let since = *start.silent.get_or_insert_with(Instant::now);
            since.elapsed() >= FROZEN_START && !start.how.fresh && start.failed.is_none()
        };
        let Some(mut start) = ({
            let mut starting = lock(&self.starting);
            match starting.get_mut(&name).map(frozen) {
                Some(true) => starting.remove(&name),
                _ => None,
            }
        }) else {
            return;
        };
        let _ = self.adb.console(serial, "kill", PROBE);
        let asked = Instant::now();
        while asked.elapsed() < CLOSE_LIMIT && matches!(start.program.try_wait(), Ok(None)) {
            sleep(Duration::from_millis(200));
        }
        let _ = start.program.kill();
        let _ = start.program.wait();
        sleep(CLOSED);
        start.how.fresh = true;
        start.silent = None;
        let again = Sdk::find(self.adb.program())
            .and_then(|sdk| sdk.start(&name, start.how, self.output(&name).as_deref()));
        match again {
            Ok(program) => start.program = program,
            Err(why) => start.failed = Some(why),
        }
        lock(&self.starting).insert(name, start);
    }

    /// Hand an agent a phone nobody uses, and keep others off it. The claim runs
    /// on with each action, and ends by itself `seconds` after the last.
    pub fn claim(&self, value: &Value) -> Result<Value, String> {
        let agent = clip(word(value, "agent"), 60);
        if agent.is_empty() {
            return Err("a claim needs the agent's name".into());
        }
        let seconds = value.get("seconds").and_then(Value::as_u64).unwrap_or(60);
        let length = Duration::from_secs(seconds.clamp(5, 3600));
        let wants = word(value, "id");
        // An agent claims its phone before every step. Looking at all the others
        // each time would cost a hundred phones a hundred looks per step, and
        // `watch` looks at them every few seconds anyway.
        let fresh = lock(&self.looked).is_some_and(|at| at.elapsed() < FRESH);
        if !(fresh && lock(&self.list).contains_key(wants)) {
            self.look();
        }
        let mut phones: Vec<Arc<Phone>> = lock(&self.list).values().cloned().collect();
        phones.retain(|phone| {
            (wants.is_empty() || phone.serial == wants) && phone.check_on().is_ok()
        });
        // Its own first, then the one that has rested longest.
        // Each is asked once, as others act on these phones meanwhile.
        phones.sort_by_cached_key(|phone| {
            let state = lock(&phone.state);
            let others = state.claimed_by() != Some(agent.as_str());
            (others, state.activity.acted)
        });
        for phone in phones {
            let list = lock(&self.list);
            // It may have left the list since.
            if !list
                .get(&phone.serial)
                .is_some_and(|now| Arc::ptr_eq(now, &phone))
            {
                continue;
            }
            let mut state = lock(&phone.state);
            if state.claimed_by().is_some_and(|holder| holder != agent) {
                continue;
            }
            state.claim = Some(Claim {
                agent,
                length,
                until: Instant::now() + length,
                working: state.claim.as_ref().is_some_and(|claim| claim.working),
            });
            drop(state);
            drop(list);
            phone.wake_screen();
            phone.match_claim();
            return Ok(phone.summary());
        }
        Err("every phone is taken or off".into())
    }

    /// Put an app on several phones, as `each` does it.
    pub fn install(&self, app: &str, file: &Path, serials: &[&str], value: &Value) -> Vec<Value> {
        self.each(serials, |phone| phone.install(app, file, value))
    }

    /// Put a picture or a video on several phones, as `each` does it.
    pub fn add_media(
        &self,
        name: &str,
        file: &Path,
        serials: &[&str],
        value: &Value,
    ) -> Vec<Value> {
        self.each(serials, |phone| phone.add_media(name, file, value))
    }

    /// Do this on several phones, a few at a time. Each has an answer of its own,
    /// in the order they were named.
    fn each(&self, serials: &[&str], what: impl Fn(&Phone) -> Value + Sync) -> Vec<Value> {
        let here = serials.iter().any(|serial| serial.starts_with("emulator-"));
        let most = if here { INSTALLS_HERE } else { INSTALLS };
        together::each(serials, most, |serial| match self.get(serial) {
            Some(phone) => what(&phone),
            None => json!({"ok": false, "detail": "this phone is not connected"}),
        })
    }

    /// End an agent's claim, also while its phone is away. False without such a
    /// phone, or when another agent has it.
    pub fn release(&self, serial: &str, agent: &str) -> bool {
        if let Some(phone) = self.get(serial) {
            let free = phone.release(agent);
            phone.match_claim();
            return free;
        }
        let agent = clip(agent, 60);
        let mut away = lock(&self.away);
        let before = away.len();
        away.retain(|_, held| held.serial != serial || held.claim.agent != agent);
        away.len() < before
    }

    /// Put a phone on the list, with the claim it had when it left.
    fn add(&self, phone: Phone) -> Arc<Phone> {
        let mut list = lock(&self.list);
        let listed = list.entry(phone.serial.clone()).or_insert_with(|| {
            let held = lock(&self.away).remove(&phone.identity());
            lock(&phone.state).claim = held.map(|held| held.claim);
            Arc::new(phone)
        });
        listed.clone()
    }

    /// Take a phone off the list. Its claim is kept until it ends.
    fn remove(&self, serial: &str) {
        let mut list = lock(&self.list);
        let Some(phone) = list.remove(serial) else {
            return;
        };
        let mut away = lock(&self.away);
        away.retain(|_, held| held.claim.holds());
        let claim = lock(&phone.state).claim.take();
        if let Some(mut claim) = claim {
            // Nothing tells it here when that is over.
            claim.rest();
            let serial = serial.into();
            away.insert(phone.identity(), Away { serial, claim });
        }
    }

    /// Keep the list current while anybody looks at it, and catch crashes of the
    /// phones on it when nobody does. Call it again after the time it returns.
    pub fn watch(&self) -> Duration {
        let due = lock(&self.tried).is_none_or(|at| at.elapsed() >= WAITING_RETRY);
        if due && lock(&self.waiting).iter().any(|held| held.failed.is_none()) {
            self.start_waiting();
        }
        let known: Vec<Arc<Phone>> = lock(&self.list).values().cloned().collect();
        // All at once, so that a slow phone holds up no other.
        thread::scope(|scope| {
            for phone in known.iter().filter(|phone| phone.claim_changed()) {
                scope.spawn(|| phone.match_claim());
            }
        });
        let within = |at: &Mutex<Option<Instant>>, seconds| {
            lock(at).is_some_and(|at| at.elapsed() < Duration::from_secs(seconds))
        };
        let idle = (!self.samsung && lock(&self.list).is_empty()) || within(&self.looked, 5);
        if !within(&self.asked, 10) && idle {
            return Duration::from_millis(200);
        }
        self.look();
        Duration::from_secs(2)
    }

    pub fn look(&self) {
        *lock(&self.looked) = Some(Instant::now());
        let mut problems = if self.adb.program() == "off" {
            Vec::new()
        } else {
            self.look_android()
        };
        #[cfg(unix)]
        if let Some(socket) = &self.vm_socket {
            match self.look_vm(socket) {
                // One that waits to be started is no problem.
                Err(_) if self.iphone.as_ref().is_some_and(|i| i.is_off()) => {}
                Err(reason) => problems.push(reason),
                Ok(()) => {}
            }
        }
        problems.extend(self.look_guests());
        problems.extend(self.look_simulators());
        *lock(&self.problem) = problems.join(". ");
    }

    fn look_android(&self) -> Vec<String> {
        let on: Vec<_> = self.instances().into_iter().filter(|one| one.on).collect();
        let found = self.adb.serials().and_then(|(serials, waiting)| {
            // Those that adb did not find by itself are connected to by address.
            let mut connected = false;
            for one in &on {
                let known = |id: &String| serials.contains(id) || waiting.contains(id);
                let [id, address] = &one.serials();
                if !known(id) && !known(address) {
                    let _ = self.adb.run(&["connect", address], PROBE);
                    connected = true;
                }
            }
            match connected {
                true => self.adb.serials(),
                false => Ok((serials, waiting)),
            }
        });
        let (mut serials, waiting) = match found {
            Ok(found) => found,
            Err(err) => {
                for phone in lock(&self.list).values().filter(|p| p.sim.is_none()) {
                    lock(&phone.state).miss();
                }
                return vec![err];
            }
        };
        // One that adb has under both of its names is one phone.
        for one in &on {
            let [id, address] = one.serials();
            if serials.contains(&id) {
                serials.retain(|serial| *serial != address);
            }
        }
        let known: Vec<Arc<Phone>> = lock(&self.list).values().cloned().collect();
        for phone in known {
            if phone.sim.is_none() && !serials.contains(&phone.serial) && !phone.gone() {
                self.remove(&phone.serial);
            }
        }
        let visit = |serial: &String| -> Result<(), String> {
            let known = lock(&self.list).get(serial).cloned();
            match known.as_ref().map(|phone| (phone, phone.here())) {
                Some((phone, Ok(true))) => {
                    phone.see_app();
                    phone.check_frozen();
                    if !lock(&phone.state).replaced {
                        phone.wake_wanted();
                        return Ok(());
                    }
                    self.remove(serial);
                }
                Some((_, Ok(false))) => return Ok(()),
                Some((_, Err(()))) => self.remove(serial),
                None => {}
            }
            let far = lock(&self.far).get(serial).cloned();
            let mut phone =
                Phone::connect(&self.adb, serial, far, self.store.as_ref()).map_err(|err| {
                    self.check_start(serial, err == BOOTING);
                    format!("{serial}: {err}")
                })?;

            if phone.emulator.is_some() {
                let _ = fingerprint::Fingerprint::new(true).apply(&phone.adb, &phone.serial);
            }

            if phone.emulator.is_none() {
                if let Some(one) = on.iter().find(|one| one.serials().contains(serial)) {
                    phone.info.name.clone_from(&one.title);
                }
            }

            if !phone.is_dm2q() {
                phone.draw_screen();
            }
            phone.see_app();
            let _ = phone.slim_status();
            let start = phone
                .emulator
                .as_ref()
                .and_then(|emulator| lock(&self.starting).remove(&emulator.name));
            let phone = self.add(phone);
            if let Some(start) = start {
                let mut power = lock(&phone.power);
                power.program = Some(start.program);
                lock(&phone.stats).back_after = Some(start.since.elapsed());
                drop(power);
                if start.slim {
                    thread::spawn(move || {
                        if let Err(err) = phone.slim(&Value::Null) {
                            phone.record("Slim mode", false, &err);
                        }
                    });
                }
            }
            Ok(())
        };

        // All at once, so a frozen phone does not hide the others.
        thread::scope(|scope| {
            for serial in &waiting {
                scope.spawn(|| self.check_start(serial, false));
            }
            let visits: Vec<_> = serials
                .iter()
                .map(|serial| scope.spawn(|| visit(serial)))
                .collect();
            visits
                .into_iter()
                .filter_map(|visit| visit.join().ok()?.err())
                .collect()
        })
    }

    #[cfg(unix)]
    fn look_vm(&self, socket: &std::path::Path) -> Result<(), String> {
        let name = socket
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .filter(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
            })
            .ok_or("Use an iPhone machine folder with letters, numbers, dots, _ or -")?;
        let id = format!("ios-vm-{name}");
        if !iphone::running(socket) {
            self.remove(&id);
            return Err(format!("Waiting for the {name} iPhone VM to start"));
        }
        let known = lock(&self.list).get(&id).cloned();
        if let Some(phone) = known {
            phone.see_app();
            return Ok(());
        }
        self.add_vm(id, name, vphone::VPhone::connect(socket)?)
    }

    fn add_vm(&self, id: String, name: &str, vm: vphone::VPhone) -> Result<(), String> {
        let phone = Phone::ios(
            &self.adb,
            id,
            name.into(),
            Box::new(vm),
            self.store.as_ref(),
        )?;
        phone.see_app();
        self.add(phone);
        Ok(())
    }

    /// Add the iPhones named in `SURFACE_IPHONES` that run, and drop those that
    /// stopped.
    fn look_guests(&self) -> Vec<String> {
        let guests = match &self.guests {
            Ok(guests) => guests,
            Err(why) => return vec![why.clone()],
        };
        let look = |(name, guest): &(String, guest::Guest)| {
            let id = format!("ios-vm-{name}");
            if !guest.running() {
                self.remove(&id);
                return Err(format!("Waiting for the iPhone {name} at {guest}"));
            }
            let known = lock(&self.list).get(&id).cloned();
            if let Some(phone) = known {
                phone.see_app();
                return Ok(());
            }
            let vm = vphone::VPhone::at(vphone::Road::Guest(guest.clone()))
                .map_err(|why| format!("{name}: {why}"))?;
            self.add_vm(id, name, vm)
        };
        guests.iter().filter_map(|one| look(one).err()).collect()
    }

    /// Add the simulators named in `SURFACE_IOS_SIMULATORS` that run, and drop
    /// those that stopped.
    fn look_simulators(&self) -> Vec<String> {
        if self.simulators.trim().is_empty() {
            return Vec::new();
        }
        let booted = simulator::booted(&self.simulators);
        let known: Vec<Arc<Phone>> = lock(&self.list)
            .values()
            .filter(|phone| phone.sim.is_some() && !phone.serial.starts_with("ios-vm-"))
            .cloned()
            .collect();
        for phone in &known {
            if !booted.iter().any(|(udid, ..)| *udid == phone.serial) {
                self.remove(&phone.serial);
            }
        }
        let mut problems = Vec::new();
        for (udid, name, ios) in booted {
            if let Some(phone) = known.iter().find(|phone| phone.serial == udid) {
                phone.see_app();
                continue;
            }
            match Phone::ios(
                &self.adb,
                udid.clone(),
                name.clone(),
                Box::new(simulator::Simulator::new(udid.clone(), name, ios)),
                self.store.as_ref(),
            ) {
                Ok(phone) => {
                    phone.see_app();
                    self.add(phone);
                }
                Err(err) => problems.push(format!("{udid}: {err}")),
            }
        }
        problems
    }

    pub fn summary(&self) -> Value {
        *lock(&self.asked) = Some(Instant::now());
        let phones: Vec<Arc<Phone>> = lock(&self.list).values().cloned().collect();
        json!({
            "devices": phones.iter().map(|phone| phone.summary()).collect::<Vec<_>>(),
            "problem": lock(&self.problem).clone(),
            "android_enabled": self.adb.program() != "off",
            "can_start": self.adb.program() != "off" || self.has_iphone(),
            "ios_setup": lock(&self.ios_setup).clone(),
        })
    }

    /// The same numbers for a monitoring program, in Prometheus's text form.
    pub fn metrics(&self) -> String {
        *lock(&self.asked) = Some(Instant::now());
        // A phone can take a while to answer, and the list is for all of them.
        let phones: Vec<Arc<Phone>> = lock(&self.list).values().cloned().collect();
        let phones: Vec<Value> = phones.iter().map(|phone| phone.summary()).collect();
        let mut out = String::new();
        let mut add = |name: &str, kind: &str, get: &dyn Fn(&Value) -> Value| {
            out += &format!("# TYPE surface_phone_{name} {kind}\n");
            for phone in &phones {
                let number = match get(phone) {
                    Value::Bool(is) => json!(u8::from(is)),
                    other => other,
                };
                if number.is_number() {
                    let id = phone["id"].as_str().unwrap_or("").replace(['"', '\\'], "_");
                    out += &format!("surface_phone_{name}{{id=\"{id}\"}} {number}\n");
                }
            }
        };
        add("answering", "gauge", &|phone| phone["answering"].clone());
        for (name, field) in [
            ("actions_worked_total", "worked"),
            ("actions_failed_total", "failed"),
            ("crashes_total", "crashes"),
            ("freezes_total", "freezes"),
        ] {
            add(name, "counter", &|phone| phone["health"][field].clone());
        }
        for (name, field) in [
            ("last_restart_seconds", "restart_s"),
            ("memory_free_megabytes", "memory_free_mb"),
            ("load", "load"),
        ] {
            add(name, "gauge", &|phone| phone["health"][field].clone());
        }
        for (name, what, share) in [
            ("touch_p50_milliseconds", "touch_ms", "p50"),
            ("touch_p95_milliseconds", "touch_ms", "p95"),
            ("read_p50_milliseconds", "read_ms", "p50"),
            ("read_p95_milliseconds", "read_ms", "p95"),
        ] {
            add(name, "gauge", &|phone| phone["health"][what][share].clone());
        }
        out
    }

    /// A phone by its serial, looked up again when it is not known yet.
    pub fn get(&self, serial: &str) -> Option<Arc<Phone>> {
        let known = lock(&self.list).get(serial).cloned();
        known.or_else(|| {
            self.look();
            lock(&self.list).get(serial).cloned()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::fs;

    /// A phone whose `adb` only prints its arguments.
    fn phone() -> Phone {
        Phone {
            serial: "p".into(),
            adb: Adb::new("echo"),
            emulator: None,
            power: Mutex::default(),
            info: Info {
                name: "Phone".into(),
                model: "M".into(),
                android: "14".into(),
                width: 1080.0,
                height: 2400.0,
                density: 2.625,
            },
            turn: Mutex::new(()),
            state: Mutex::default(),
            slim: Mutex::default(),
            still: Mutex::default(),
            stats: Mutex::default(),
            failures: Mutex::default(),
            hands: Mutex::default(),
            eyes: Mutex::default(),
            reader: Mutex::default(),
            sim: None,
        }
    }

    #[test]
    fn a_phone_that_does_not_answer_says_so() {
        let mut phone = phone();
        assert_eq!(phone.summary()["answering"], true);
        phone.adb = Adb::new("no-such-adb");
        phone.see_app();
        assert_eq!(phone.summary()["answering"], false);
        let began = Instant::now();
        let out = phone.act(&json!({"type": "back"}));
        assert!(
            out["detail"].as_str().unwrap().contains("has not answered"),
            "{out}"
        );
        assert!(
            began.elapsed() < Duration::from_secs(1),
            "said at once, not after a wait"
        );
    }

    /// A stand-in `adb` and emulator made of files in `dir`: `on` is there while
    /// the phone runs, and `broken` keeps it from starting.
    #[cfg(unix)]
    fn pretend(dir: &std::path::Path) -> Phones {
        let make = r#"cd "$0" && mkdir -p avd/hardware-qemu.ini.lock && touch on
: > disabled
cat > adb <<END
#!/bin/sh
cd "$0"
case "\$*" in
  devices) echo List; [ -e on ] && printf 'emulator-5554\tdevice\n'; exit 0;;
  *"emu avd path") echo "$0/avd"; exit 0;;
  *"emu kill") [ -e stuck ] || rm -rf on frozen avd/hardware-qemu.ini.lock; exit 0;;
  *"emu avd name") [ -e on ]; exit;;
esac
[ -e frozen ] && { echo "device offline" >&2; exit 1; }
[ -e on ] || { echo "device not found" >&2; exit 1; }
settings() { case "\$1" in get) cat slim 2>/dev/null || echo null;; put) echo "\$4" > slim;; delete) rm -f slim;; esac; }
for line; do :; done
case "\$*" in
  *"r=\\\$(settings get global surface_slim"*) eval "\$line";;
  *"getprop sys.boot_completed; getprop ro.boot"*) printf '1\nPixel_A\nSdk\n14\nPhysical size: 1080x2400\nPhysical density: 420\n';;
  *"dumpsys window"*) echo "mCurrentFocus=Window{1 u0 org.chat/org.chat.Main}";;
  *monkey*) echo "\$*" >> opened; echo "Events injected: 1";;
  *"settings get global surface_slim"*) cat slim 2>/dev/null || echo null; echo '12-16 10:00:00.000'; sed 's/^/package:/' disabled;;
  *"pm list packages -e"*) for p in com.google.android.gm com.google.android.youtube com.google.android.apps.maps org.chat; do grep -qx \$p disabled || echo package:\$p; done;;
  *" shell") while IFS= read -r l; do
    case "\$l" in
      "{ "*) "$0/adb" -s x shell "\$l"; r=\$?;;
      echo*) eval "\$l";;
      *app_process*) exit 1;;
    esac; done;;
  *queriesPackages*) echo 'queriesPackages=[com.google.android.apps.maps, x]';;
  *"pm disable-user"*) echo "\$*" | sed 's/.*for p in //;s/;.*//' | tr ' ' '\n' >> disabled;;
  *"pm enable"*) for p in \$(echo "\$*" | sed 's/.*for p in //;s/;.*//'); do grep -vx \$p disabled > left; mv left disabled; done;;
  *logcat*) echo '12-16 10:00:05.000'; cat asked 2>/dev/null;;
esac
END
chmod +x adb
echo 'cd "$1"; echo "$@" >> started; [ -e broken ] && { echo "ERROR | No disk space"; exit 1; }; mkdir -p avd/hardware-qemu.ini.lock; touch on; sleep 2' > emulator
printf '%s\n' "$0" /bin/sh 4 sh "$0/emulator" "$0" -no-window > avd/emu-launch-params.txt"#;
        fs::create_dir_all(dir).unwrap();
        // A shell writes them: a file this program has open cannot be run.
        let made = std::process::Command::new("sh")
            .args(["-c", make])
            .arg(dir)
            .status()
            .unwrap();
        assert!(made.success());
        Phones::new(
            Adb::new(dir.join("adb").to_string_lossy()),
            Some(dir.join("store")),
        )
    }

    /// Change the stand-in `adb`. A shell writes this too: while this program has
    /// it open, a command that another test starts at that moment holds it open
    /// as well, and Linux then refuses to run it.
    #[cfg(unix)]
    fn change_adb(dir: &std::path::Path, changes: &[(&str, &str)]) {
        let mut script = fs::read_to_string(dir.join("adb")).unwrap();
        for (from, to) in changes {
            assert!(script.contains(from), "nothing to change: {from}");
            script = script.replace(from, to);
        }
        fs::write(dir.join("adb.new"), script).unwrap();
        let made = std::process::Command::new("sh")
            .args(["-c", r#"cat "$0/adb.new" > "$0/adb""#])
            .arg(dir)
            .status()
            .unwrap();
        assert!(made.success());
    }

    #[cfg(unix)]
    fn pretend_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("surface-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[cfg(unix)]
    #[test]
    fn saved_samsung_answers_after_a_slow_window_query() {
        let dir = pretend_dir("samsung");
        let phones = pretend(&dir);
        change_adb(
            &dir,
            &[
                (r"Pixel_A\nSdk\n14", r"\nSM-S916B\n13"),
                (
                    r#""dumpsys window"*) echo"#,
                    r#""dumpsys window"*) sleep 5; echo"#,
                ),
            ],
        );
        phones.look();
        let summary = phones.named("SM-S916B").unwrap().summary();
        assert_eq!(summary["emulated"], false, "no Android SDK console");
        assert_eq!(summary["answering"], true, "{summary}");
        assert_eq!(summary["app"], "org.chat");
        drop(phones);
        fs::remove_dir_all(dir).unwrap();
    }

    /// Look until the phone is in this state, without waiting for a real crash.
    #[cfg(unix)]
    fn look_until(phones: &Phones, phone: &Phone, power: &str) {
        for _ in 0..200 {
            phones.look();
            if let Some(at) = &mut lock(&phone.power).missing {
                *at = at.checked_sub(REALLY_GONE).unwrap_or(*at);
            }
            if let Some(at) = &mut lock(&phone.state).silent {
                *at = at.checked_sub(FROZEN).unwrap_or(*at);
            }
            if phone.summary()["power"] == power {
                return;
            }
            sleep(Duration::from_millis(20));
        }
        panic!("never {power}: {}", phone.summary());
    }

    /// Like `pretend`, but the file `name` says which emulator has the port, and
    /// `killed` which ones were told to close.
    #[cfg(unix)]
    fn pretend_port(dir: &std::path::Path) -> Phones {
        let phones = pretend(dir);
        fs::write(dir.join("name"), "Pixel_A").unwrap();
        change_adb(
            dir,
            &[
                (
                    r#"printf '1\nPixel_A\nSdk"#,
                    r#"printf "1\n$(cat name)\nSdk"#,
                ),
                (r#"Physical density: 420\n'"#, r#"Physical density: 420\n""#),
                (
                    r#"echo "mCurrentFocus=Window{1 u0 org.chat/org.chat.Main}""#,
                    r#"echo "mCurrentFocus=Window{1 u0 org.chat/org.chat.Main}"; echo "avd=$(cat name)""#,
                ),
                (
                    r#"  *"emu kill")"#,
                    r#"  *"emu kill") cat name >> killed; echo >> killed;"#,
                ),
                (
                    r#"*"emu avd name") [ -e on ]; exit;;"#,
                    r#"*"emu avd name") [ -e on ] || exit 1; cat name; echo; echo OK; exit 0;;"#,
                ),
                (
                    r#"  *monkey*)"#,
                    r#"  *"input "*) echo "$(cat name) $*" >> touched;;
  *monkey*)"#,
                ),
            ],
        );
        phones
    }

    #[cfg(unix)]
    #[test]
    fn another_emulator_on_the_same_port_is_another_phone() {
        let dir = pretend_dir("port");
        let phones = pretend_port(&dir);
        let phone = phones.get("emulator-5554").expect("the phone");
        phones
            .claim(&json!({"id": "emulator-5554", "agent": "a"}))
            .unwrap();
        let tap = json!({"type": "tap", "x": 5, "y": 5, "agent": "a"});
        assert_eq!(phone.act(&tap)["ok"], true, "{}", phone.act(&tap));
        let before = fs::read_to_string(dir.join("touched")).unwrap();

        // It crashed and another took its port between two looks.
        fs::write(dir.join("name"), "Pixel_B").unwrap();
        lock(&phone.state).seen = None;
        let out = phone.act(&tap);
        assert_eq!(out["ok"], false, "{out}");
        assert!(phone.stop().is_err());
        assert_eq!(fs::read_to_string(dir.join("touched")).unwrap(), before);
        assert!(!dir.join("killed").exists());

        phones.look();
        let now = phones.get("emulator-5554").expect("the other phone");
        assert_eq!(now.summary()["name"], "Pixel B");
        assert_eq!(
            now.summary()["claimed_by"],
            Value::Null,
            "{}",
            now.summary()
        );
        assert_eq!(now.act(&json!({"type": "back"}))["ok"], true);
        now.stop().unwrap();
        assert_eq!(fs::read_to_string(dir.join("killed")).unwrap(), "Pixel_B\n");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_crashed_phone_does_not_close_the_one_on_its_port() {
        let dir = pretend_dir("port-kill");
        let phones = pretend_port(&dir);
        let phone = phones.get("emulator-5554").expect("the phone");
        // The other one runs, but adb does not list it yet.
        fs::write(dir.join("name"), "Pixel_B").unwrap();
        change_adb(
            &dir,
            &[(
                r#"devices) echo List; [ -e on ]"#,
                r#"devices) echo List; [ -e listed ]"#,
            )],
        );
        for _ in 0..8 {
            phones.look();
            if let Some(at) = &mut lock(&phone.power).missing {
                *at = at.checked_sub(REALLY_GONE).unwrap_or(*at);
            }
            if let Some(at) = &mut lock(&phone.state).silent {
                *at = at.checked_sub(FROZEN).unwrap_or(*at);
            }
        }
        assert!(!dir.join("killed").exists(), "the other phone was closed");
        assert!(!dir.join("started").exists(), "its port is taken");
        assert!(lock(&phones.list).is_empty(), "the crashed phone is gone");

        fs::write(dir.join("listed"), "").unwrap();
        let now = phones.get("emulator-5554").expect("the other phone");
        assert_eq!(now.summary()["name"], "Pixel B");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_swipe_can_hold_first() {
        let dir = pretend_dir("hold");
        let phones = pretend(&dir);
        change_adb(
            &dir,
            &[(
                "  *\"dumpsys window\"*)",
                "  *\"input swipe\"*|*\"input draganddrop\"*) echo \"${*#* shell }\" >> swiped;;\n  *\"dumpsys window\"*)",
            )],
        );
        let phone = phones.get("emulator-5554").expect("the phone");
        for hold in [true, false] {
            let act =
                json!({"type": "swipe", "from": [5, 90], "to": [5, 30], "ms": 800, "hold": hold});
            assert_eq!(phone.act(&act)["ok"], true);
        }
        let swiped = fs::read_to_string(dir.join("swiped")).unwrap();
        let sent: Vec<&str> = swiped.lines().collect();
        assert_eq!(sent.len(), 2, "{swiped}");
        assert!(sent[0].contains("input draganddrop 5 90 5 30 800;"));
        assert!(sent[1].contains("input swipe 5 90 5 30 800;"));
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_turned_phone_is_as_wide_as_it_is_seen() {
        let dir = pretend_dir("turned");
        let phones = pretend(&dir);
        change_adb(
            &dir,
            &[(
                r#"  *"dumpsys window"*)"#,
                r#"  *"uiautomator dump"*) echo '<hierarchy rotation="1"><node text="Go" clickable="true" class="android.widget.Button" bounds="[2200,900][2300,1000]"/></hierarchy>';;
  *screenrecord*) echo "$*";;
  *"input swipe"*) echo "$*" >> swiped;;
  *"dumpsys window"*) echo "    init=1080x2400 420dpi mMinSizeOfResizeableTaskDp=220 cur=$(cat turned 2>/dev/null || echo 1080x2400) app=1080x2400 rng=1080x1017-2400x2337";"#,
            )],
        );
        let phone = phones.get("emulator-5554").expect("the phone");
        let size = |value: Value| (value["width"].as_f64(), value["height"].as_f64());
        let video = || {
            let out = phone.video().unwrap().wait_with_output().unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        assert_eq!(size(phone.summary()), (Some(1080.0), Some(2400.0)));
        assert!(video().contains("--size 720x1600"), "{}", video());

        fs::write(dir.join("turned"), "2400x1080").unwrap();
        phones.look();
        assert_eq!(size(phone.summary()), (Some(2400.0), Some(1080.0)));
        assert_eq!(size(phone.look().unwrap()), (Some(2400.0), Some(1080.0)));
        assert!(video().contains("--size 1600x720"), "{}", video());
        let out = phone.act(&json!({"type": "scroll", "dy": 5000, "x": 1200, "y": 540}));
        assert_eq!(out["ok"], true, "{out}");
        let swiped = fs::read_to_string(dir.join("swiped")).unwrap();
        assert!(swiped.contains("swipe 1200 810 1200 270 "), "{swiped}");

        fs::remove_file(dir.join("turned")).unwrap();
        phones.look();
        assert_eq!(size(phone.summary()), (Some(1080.0), Some(2400.0)));
        fs::write(dir.join("turned"), "2400x1080").unwrap();
        let look = phone.look().unwrap();
        assert_eq!(size(look), (Some(2400.0), Some(1080.0)), "it just turned");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_crashed_phone_comes_back_with_its_app_and_history() {
        let dir = pretend_dir("crash");
        let phones = pretend(&dir);
        let phone = phones.get("emulator-5554").expect("the phone");
        assert_eq!(phone.summary()["power"], "on");
        phone.act(&json!({"type": "back", "agent": "reply-check"}));

        fs::remove_file(dir.join("on")).unwrap();
        phones.look();
        assert_eq!(
            phone.summary()["power"],
            "on",
            "adb may only have looked away"
        );
        assert_eq!(phone.summary()["answering"], false);
        look_until(&phones, &phone, "restarting");
        let refused = phone.act(&json!({"type": "back"}));
        assert!(refused["detail"]
            .as_str()
            .unwrap()
            .contains("starting again"));
        assert!(phone.restart().is_ok(), "already on its way");

        look_until(&phones, &phone, "on");
        let now = phone.summary();
        assert_eq!(
            (now["answering"].as_bool(), now["agent"].as_str()),
            (Some(true), Some("reply-check"))
        );
        let log = phone.log();
        let seen: Vec<_> = (0..3)
            .map(|n| log["log"][n]["doing"].as_str().unwrap())
            .collect();
        assert_eq!(seen, ["Phone is back", "Phone crashed", "Going back"]);
        let started = fs::read_to_string(dir.join("started")).unwrap();
        assert!(
            started.trim().ends_with("-no-window -port 5554"),
            "{started}"
        );
        assert!(fs::read_to_string(dir.join("opened"))
            .unwrap()
            .contains("org.chat"));
        assert!(phone.restart().is_err(), "it is running");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn one_missed_check_does_not_refuse_the_next_action() {
        let dir = pretend_dir("hiccup");
        let phones = pretend(&dir);
        let phone = phones.get("emulator-5554").expect("the phone");
        fs::write(dir.join("frozen"), "").unwrap();
        phones.look();
        assert_eq!(phone.summary()["answering"], false);
        let out = phone.act(&json!({"type": "back"}));
        assert_eq!(out["ok"], false, "it is still frozen: {out}");
        fs::remove_file(dir.join("frozen")).unwrap();
        phone.see_app();

        fs::write(dir.join("frozen"), "").unwrap();
        phones.look();
        fs::remove_file(dir.join("frozen")).unwrap();
        let out = phone.act(&json!({"type": "back"}));
        assert_eq!(out["ok"], true, "it only missed one check: {out}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_frozen_phone_is_closed_and_started_fresh() {
        let dir = pretend_dir("freeze");
        let phones = pretend(&dir);
        let phone = phones.get("emulator-5554").expect("the phone");
        fs::write(dir.join("frozen"), "").unwrap();
        phones.look();
        assert_eq!(phone.summary()["power"], "on", "one miss is not a freeze");
        assert_eq!(phone.summary()["answering"], false);
        look_until(&phones, &phone, "restarting");
        look_until(&phones, &phone, "on");
        let health = phone.summary()["health"].clone();
        assert_eq!(
            (health["freezes"].as_u64(), health["crashes"].as_u64()),
            (Some(1), Some(0))
        );
        let started = fs::read_to_string(dir.join("started")).unwrap();
        assert!(started.contains("-no-snapshot-load"), "{started}");
        assert!(phones
            .metrics()
            .contains("surface_phone_freezes_total{id=\"emulator-5554\"} 1"));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// The server and `surface phone slim` each know the phone by themselves.
    #[cfg(unix)]
    #[test]
    fn slim_mode_changed_by_two_programs_can_be_undone() {
        let dir = pretend_dir("slim-two");
        let server = pretend(&dir);
        let phone = server.get("emulator-5554").expect("the phone");
        let disabled = || fs::read_to_string(dir.join("disabled")).unwrap();
        phone.slim(&json!({"keep": ["office"]})).unwrap();
        assert_eq!(disabled(), "com.google.android.youtube\n");

        let command = Phones::new(
            Adb::new(dir.join("adb").to_string_lossy()),
            Some(dir.join("other-store")),
        );
        let same = command.get("emulator-5554").expect("the same phone");
        same.slim(&Value::Null).unwrap();
        assert!(disabled().contains("android.gm"));

        let open = |app: &str| phone.act(&json!({"type": "open", "app": app}));
        let out = open("com.google.android.youtube");
        assert_eq!(out["ok"], true, "{out}");
        assert_eq!(disabled(), "com.google.android.gm\n");
        let left = fs::read_to_string(dir.join("slim")).unwrap();
        assert_eq!(left, "com.google.android.gm\n", "it is still remembered");
        open("com.google.android.gm");
        assert_eq!(
            disabled(),
            "",
            "the server wakes what the other one put off"
        );

        same.slim(&Value::Null).unwrap();
        assert_eq!(phone.unslim().unwrap()["on"], false);
        assert_eq!(disabled(), "");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_app_that_android_keeps_off_is_not_forgotten() {
        let dir = pretend_dir("slim-refused");
        let phones = pretend(&dir);
        let phone = phones.get("emulator-5554").expect("the phone");
        phone.slim(&Value::Null).unwrap();
        change_adb(
            &dir,
            &[(
                r#"*"pm enable"*) for"#,
                r#"*"pm enable"*) [ -e refuses ] && exit 0; for"#,
            )],
        );
        fs::write(dir.join("refuses"), "").unwrap();
        let open = json!({"type": "open", "app": "com.google.android.youtube"});
        assert_eq!(phone.act(&open)["ok"], false, "it is still off");
        phone.slim(&json!({"keep": ["media"]})).unwrap();
        assert!(phone.unslim().is_err());
        fs::remove_file(dir.join("refuses")).unwrap();
        assert_eq!(phone.unslim().unwrap()["on"], false);
        assert_eq!(fs::read_to_string(dir.join("disabled")).unwrap(), "");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn slim_mode_can_be_undone_exactly() {
        let dir = pretend_dir("slim");
        let phones = pretend(&dir);
        // Switched off by somebody else, so it stays off.
        fs::write(dir.join("disabled"), "com.android.bips\n").unwrap();
        let phone = phones.get("emulator-5554").expect("the phone");
        let disabled = || fs::read_to_string(dir.join("disabled")).unwrap();
        assert!(phone.slim(&json!({"keep": ["everything"]})).is_err());

        let slim = phone.slim(&Value::Null).unwrap();
        assert_eq!(
            slim["off"],
            json!(["com.google.android.youtube", "com.google.android.gm"])
        );
        assert!(
            !disabled().contains("maps"),
            "an installed app says it needs it"
        );

        // Another app opens one of them.
        fs::write(
            dir.join("asked"),
            "I ActivityTaskManager: START u0 {act=x pkg=com.google.android.gm} from uid 1\n",
        )
        .unwrap();
        phones.look();
        assert!(!disabled().contains("android.gm"), "it was woken");
        fs::remove_file(dir.join("asked")).unwrap();

        let slim = phone.slim(&json!({"keep": ["media"]})).unwrap();
        assert_eq!(slim["off"], json!(["com.google.android.gm"]));
        assert_eq!(phone.unslim().unwrap()["on"], false);
        assert_eq!(disabled(), "com.android.bips\n");
        assert!(!dir.join("slim").exists(), "nothing is left on the phone");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_app_is_installed_and_opened_by_whoever_may_use_the_phone() {
        let dir = pretend_dir("install");
        let phones = pretend(&dir);
        change_adb(
            &dir,
            &[(
                "  *monkey*)",
                "  *install*) [ -e full ] && { echo 'adb: failed to install an app.apk: Failure [INSTALL_FAILED_INSUFFICIENT_STORAGE]' >&2; exit 1; }; echo \"$*\" >> installed;;\n  *monkey*) [ -e gone ] && { echo 'error: device offline' >&2; exit 1; }; [ -e bare ] && { echo 'No activities found to run, monkey aborted.'; exit 0; };",
            )],
        );
        phones.look();
        let phone = phones.get("emulator-5554").unwrap();
        let file = dir.join("an app.apk");
        let install = |who: Value| phone.install("org.app", &file, &who);
        assert_eq!(
            phones.claim(&json!({"agent": "first"})).unwrap()["id"],
            "emulator-5554"
        );
        assert_eq!(install(json!({"agent": "second"}))["ok"], false);
        assert!(
            !dir.join("installed").exists(),
            "another agent has the phone"
        );

        let out = install(json!({"agent": "first"}));
        assert_eq!(out["ok"], true, "{out}");
        let line = fs::read_to_string(dir.join("installed")).unwrap();
        assert_eq!(
            line.trim(),
            format!("-s emulator-5554 install -r -t {}", file.display())
        );
        let opened = fs::read_to_string(dir.join("opened")).unwrap();
        assert!(opened.contains("org.app"), "{opened}");
        assert_eq!(phone.summary()["doing"], "Installing org.app");

        fs::write(dir.join("bare"), "").unwrap();
        let out = install(json!({"agent": "first"}));
        assert_eq!(out["ok"], true, "a keyboard has nothing to open: {out}");
        assert!(out["detail"].as_str().unwrap().contains("no screen"));
        fs::write(dir.join("gone"), "").unwrap();
        let out = install(json!({"agent": "first"}));
        assert_eq!(out["ok"], false, "the phone went away: {out}");
        let detail = out["detail"].as_str().unwrap();
        assert!(detail.contains("was not opened"), "{detail}");
        fs::remove_file(dir.join("gone")).unwrap();

        fs::remove_file(dir.join("opened")).unwrap();
        fs::write(dir.join("full"), "").unwrap();
        let out = install(json!({"agent": "first"}));
        assert_eq!(
            (out["ok"].as_bool(), out["detail"].as_str()),
            (Some(false), Some("the phone has too little space left"))
        );
        assert!(
            !dir.join("opened").exists(),
            "what is not there is not opened"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_picture_is_in_the_gallery_before_it_counts_as_added() {
        let dir = pretend_dir("media");
        let phones = pretend(&dir);
        change_adb(
            &dir,
            &[(
                "  *monkey*)",
                "  *\" push \"*) [ -e full ] && { echo 'adb: error: failed to copy: remote No space left on device' >&2; exit 1; }; echo \"$*\" >> pushed;;\n  *MEDIA_SCANNER*) echo \"$line\" >> listed; [ -e deaf ] || echo listed;;\n  *monkey*)",
            )],
        );
        phones.look();
        let phone = phones.get("emulator-5554").unwrap();
        let file = dir.join("kept.png");
        let add = |who: &str| phone.add_media("cat.png", &file, &json!({"agent": who}));
        phones.claim(&json!({"agent": "first"})).unwrap();
        assert_eq!(add("second")["ok"], false);
        assert!(!dir.join("pushed").exists(), "another agent has the phone");

        let out = add("first");
        assert_eq!(out["ok"], true, "{out}");
        let there = "/storage/emulated/0/DCIM/Surface/cat.png";
        assert_eq!(
            fs::read_to_string(dir.join("pushed")).unwrap().trim(),
            format!("-s emulator-5554 push {} {there}", file.display())
        );
        let asked = fs::read_to_string(dir.join("listed")).unwrap();
        assert!(
            asked.contains(there) && asked.contains("is_pending=0"),
            "{asked}"
        );

        fs::write(dir.join("deaf"), "").unwrap();
        let out = add("first");
        assert_eq!(out["ok"], false, "no app is shown it yet: {out}");
        assert!(out["detail"].as_str().unwrap().contains(there), "{out}");
        fs::write(dir.join("full"), "").unwrap();
        assert_eq!(
            add("first")["detail"],
            "the phone has too little space left"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_failure_keeps_a_picture_unless_the_agent_goes_on() {
        let dir = pretend_dir("failure");
        let phones = pretend(&dir);
        let screen = surface_core::Frame::new(1080, 2400, surface_core::Color::rgb(9, 90, 200));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("screen.png"), surface_core::encode_png(&screen)).unwrap();
        change_adb(
            &dir,
            &[(
                "  *monkey*)",
                "  *screencap*) echo x >> shots; cat screen.png;;\n  *monkey*)",
            )],
        );
        phones.look();
        let phone = phones.get("emulator-5554").unwrap();
        let fail = || {
            let out = phone.act(&json!({"type": "key", "key": "no such key"}));
            assert_eq!(out["ok"], false);
            phone.picture_failure(&out);
            out["step"].as_u64().unwrap()
        };
        let (first, last) = (fail(), fail());
        let until = Instant::now() + Duration::from_secs(10);
        while phone.failure(last).is_none() && Instant::now() < until {
            sleep(Duration::from_millis(20));
        }
        let kept = surface_core::decode_png(&phone.failure(last).unwrap()).unwrap();
        assert_eq!((kept.width, kept.height), (540, 1200));
        assert_eq!(kept.pixel(200, 700), screen.pixel(0, 0));
        assert!(phone.failure(first).is_none(), "the agent went on after it");
        assert_eq!(fs::read_to_string(dir.join("shots")).unwrap(), "x\n");
        let log = phone.log();
        assert_eq!(log["log"][0]["picture"], true);
        assert!(log["log"][1]["picture"].is_null());

        // What was never tried has no picture, and no more than four are kept.
        phones.claim(&json!({"agent": "first"})).unwrap();
        let refused = phone.act(&json!({"agent": "second", "type": "back"}));
        assert!(refused["step"].is_null(), "{refused}");
        assert!(phone.gave_up(&json!({"agent": "second"})).is_err());
        for _ in 0..4 {
            let out = phone
                .gave_up(&json!({"agent": "first", "detail": "no way in"}))
                .unwrap();
            assert_eq!(out["picture"], true);
        }
        assert!(phone.failure(last).is_none());
        assert_eq!(phone.log()["log"][0]["detail"], "no way in");
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_phone_is_free_again_after_its_agent_gave_up_and_went_away() {
        let dir = pretend_dir("gave-up-claim");
        let phones = pretend(&dir);
        phones.claim(&json!({"agent": "A"})).unwrap();
        let phone = phones.get("emulator-5554").unwrap();
        phone.gave_up(&json!({"agent": "A"})).unwrap();
        let other = || phones.claim(&json!({"agent": "B"}));
        assert!(other().is_err(), "its time starts again");
        lock(&phone.state).claim.as_mut().unwrap().until = Instant::now();
        assert!(other().is_ok(), "nobody works on it");
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn each_phone_answers_for_its_own_install() {
        let dir = pretend_dir("installs");
        let phones = pretend(&dir);
        change_adb(&dir, &[("  *monkey*)", "  *install*) ;;\n  *monkey*)")]);
        phones.look();
        let file = dir.join("app.apk");
        let named = ["gone", "emulator-5554", "10.0.0.1:5555"];
        let out = phones.install("org.app", &file, &named, &json!({"by": "You"}));
        let short: Vec<_> = out
            .iter()
            .map(|o| (o["id"].as_str().unwrap(), o["ok"] == true))
            .collect();
        assert_eq!(
            short,
            [
                ("gone", false),
                ("emulator-5554", true),
                ("10.0.0.1:5555", false)
            ]
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_claimed_phone_is_for_one_agent() {
        let dir = pretend_dir("claim");
        let phones = pretend(&dir);
        assert!(phones.claim(&json!({})).is_err());
        let got = phones.claim(&json!({"agent": "first"})).unwrap();
        assert_eq!(
            (got["id"].as_str(), got["claimed_by"].as_str()),
            (Some("emulator-5554"), Some("first"))
        );
        assert!(phones.claim(&json!({"agent": "second"})).is_err());
        let phone = phones.get("emulator-5554").unwrap();
        let act = |who: Value| {
            let mut action = json!({"type": "back"});
            action
                .as_object_mut()
                .unwrap()
                .extend(who.as_object().unwrap().clone());
            phone.act(&action)["ok"] == true
        };
        assert!(act(json!({"agent": "first"})));
        assert!(!act(json!({"agent": "second"})));
        assert!(!act(json!({})), "an agent without a name is not the first");
        assert!(act(json!({"by": "You"})), "a person may step in");
        phone.release("second");
        assert!(phones.claim(&json!({"agent": "second"})).is_err());
        phone.release("first");
        assert!(phones.claim(&json!({"agent": "second"})).is_ok());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_claim_lasts_as_long_as_the_action_it_is_for() {
        let dir = pretend_dir("long-action");
        let phones = pretend(&dir);
        phones.claim(&json!({"agent": "A", "seconds": 5})).unwrap();
        let phone = phones.get("emulator-5554").unwrap();
        let other = || phones.claim(&json!({"agent": "B"}));
        thread::scope(|scope| {
            let long =
                scope.spawn(|| phone.act(&json!({"type": "wait", "ms": 1500, "agent": "A"})));
            while !lock(&phone.state).busy {
                sleep(Duration::from_millis(5));
            }
            lock(&phone.state).claim.as_mut().unwrap().until = Instant::now();
            assert!(other().is_err(), "A still works on it");
            assert_eq!(long.join().unwrap()["ok"], true);
        });
        assert!(other().is_err(), "its time starts when the action ends");
        lock(&phone.state).claim.as_mut().unwrap().until = Instant::now();
        assert!(other().is_ok());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn only_the_agent_that_has_a_phone_lets_it_go() {
        let dir = pretend_dir("let-go");
        let phones = pretend(&dir);
        let long = "a".repeat(70) + " ";
        phones.claim(&json!({"agent": long})).unwrap();
        assert!(!phones.release("emulator-5554", "B"));
        assert!(phones.claim(&json!({"agent": "B"})).is_err());
        assert!(phones.release("emulator-5554", &long), "as it was claimed");
        assert!(phones.claim(&json!({"agent": "B"})).is_ok());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A person at the page touches the phone while an agent's look is read.
    #[cfg(unix)]
    #[test]
    fn a_look_that_something_was_done_during_holds_no_lines() {
        let dir = pretend_dir("look-race");
        let phones = pretend(&dir);
        give_reader(
            &dir,
            r#"tree) touch reading; while [ -e slow ]; do sleep 0.05; done
  echo "surface ok <hierarchy><node package='org.chat' text='Old' clickable='true' enabled='true' bounds='[0,0][90,90]'></node></hierarchy>";;
  rest) echo "surface ok ";;"#,
        );
        let phone = phones.get("emulator-5554").unwrap();
        fs::write(dir.join("slow"), "").unwrap();
        let look = thread::scope(|scope| {
            let look = scope.spawn(|| phone.look().unwrap());
            while !dir.join("reading").exists() {
                sleep(Duration::from_millis(5));
            }
            let mut state = lock(&phone.state);
            state.activity.begin(&json!({"by": "You"}));
            state.activity.end(true, "tapped");
            drop(state);
            fs::remove_file(dir.join("slow")).unwrap();
            look.join().unwrap()
        });
        let tap = |look: &Value| phone.act(&json!({"type": "tap", "n": 1, "look": look["look"]}));
        let refused = tap(&look);
        assert!(
            refused["detail"].as_str().unwrap().contains("look again"),
            "{refused}"
        );
        assert_eq!(tap(&phone.look().unwrap())["ok"], true);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_app_is_only_missing_when_the_phone_says_so() {
        let dir = pretend_dir("missing-app");
        let phones = pretend(&dir);
        change_adb(
            &dir,
            &[(
                r#"  *monkey*)"#,
                r#"  *monkey*) [ -e broken-line ] && { echo "error: closed" >&2; exit 1; }; [ -e none ] && { echo "** No activities found to run, monkey aborted."; exit 0; };"#,
            )],
        );
        let phone = phones.get("emulator-5554").unwrap();
        let open = || phone.act(&json!({"type": "open", "app": "org.chat"}))["detail"].to_string();
        assert!(open().contains("opened"));
        fs::write(dir.join("none"), "").unwrap();
        assert!(open().contains("not installed"));
        fs::write(dir.join("broken-line"), "").unwrap();
        let why = open();
        assert!(!why.contains("not installed"), "{why}");
        fs::remove_dir_all(&dir).unwrap();
    }

    /// `adb` stops listing a phone when its cable or its connection drops.
    #[cfg(unix)]
    #[test]
    fn a_claimed_phone_is_awake() {
        let dir = pretend_dir("asleep");
        let phones = pretend(&dir);
        let wake = "*mWakefulness*WAKEUP*) [ -e asleep ] && { rm asleep; echo woke; }; exit 0;;";
        change_adb(
            &dir,
            &[(
                "  *\"dumpsys window\"*)",
                &format!("  {wake}\n  *\"dumpsys window\"*)"),
            )],
        );
        let ask = json!({"agent": "A", "id": "emulator-5554", "seconds": 60});
        phones.claim(&ask).unwrap();
        // The screen goes dark by itself between two steps too.
        for _ in 0..2 {
            fs::write(dir.join("asleep"), "").unwrap();
            phones.claim(&ask).unwrap();
            assert!(!dir.join("asleep").exists());
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_phone_with_a_pin_is_told_at_once_and_left_alone() {
        let dir = pretend_dir("pin");
        let phones = pretend(&dir);
        let lock_screen = r#"*mWakefulness*WAKEUP*)
    input() { :; }
    wm() { echo x >> dismissed; rm showing; }
    dumpsys() { case "$*" in
      power) echo mWakefulness=Awake;;
      trust) echo ' User "Owner" (id=0) (current): trusted=0, deviceLocked='$([ -e pin ] && echo 1 || echo 0)
        echo ' User "Work" (id=10): trusted=0, deviceLocked=1';;
      window) echo isKeyguardShowing=$([ -e showing ] && echo true);;
      *) echo x >> tries; [ -e showing ] || echo "mCurrentFocus=Window{1 u0 org.chat/org.chat.Main}";;
    esac; }
    line="$*"; eval "${line#* shell }"; exit 0;;"#;
        change_adb(
            &dir,
            &[(
                "  *\"dumpsys window\"*)",
                &format!("  {lock_screen}\n  *\"dumpsys window\"*)"),
            )],
        );
        let ask = json!({"agent": "A", "id": "emulator-5554", "seconds": 60});
        for name in ["pin", "showing"] {
            fs::write(dir.join(name), "").unwrap();
        }
        assert_eq!(phones.claim(&ask).unwrap()["locked"], true);
        assert!(!dir.join("tries").exists(), "nothing is waited for");
        assert!(!dir.join("dismissed").exists());

        // A lock screen that is only swiped away is no lock.
        fs::remove_file(dir.join("pin")).unwrap();
        assert_eq!(phones.claim(&ask).unwrap()["locked"], false);
        assert!(dir.join("dismissed").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_slow_phone_does_not_hold_up_the_animations_of_others() {
        let dir = pretend_dir("still-many");
        let phones = pretend(&dir);
        change_adb(
            &dir,
            &[
                (
                    r"printf 'emulator-5554\tdevice\n'",
                    r"printf 'A\tdevice\nB\tdevice\nC\tdevice\n'",
                ),
                (
                    "  *\"dumpsys window\"*)",
                    "  *surface_still*) echo x >> asks; sleep 1; echo moving;;\n  *\"dumpsys window\"*)",
                ),
            ],
        );
        phones.look();
        let began = Instant::now();
        phones.watch();
        let took = began.elapsed();
        let asks = || fs::read_to_string(dir.join("asks")).map_or(0, |text| text.lines().count());
        assert_eq!(asks(), 3);
        assert!(took < Duration::from_millis(2500), "one by one: {took:?}");
        phones.watch();
        assert_eq!(asks(), 3, "and each only once");
        let _ = fs::remove_dir_all(dir);
    }

    /// The stand-in keeps Android's settings in files and runs the real commands.
    #[cfg(unix)]
    fn give_settings(dir: &std::path::Path) {
        let settings = r#"*surface_still*) echo x >> asks
    settings() { case $1 in
      get) cat "set-$3" 2>/dev/null || echo null;;
      put) echo "$4" > "set-$3";;
      delete) rm -f "set-$3";;
    esac; }
    line="$*"; eval "${line#* shell }"; exit $?;;"#;
        change_adb(
            dir,
            &[(
                "  *\"dumpsys window\"*)",
                &format!("  {settings}\n  *\"dumpsys window\"*)"),
            )],
        );
        fs::write(dir.join("set-window_animation_scale"), "1.0\n").unwrap();
        fs::write(dir.join("set-transition_animation_scale"), "0.5\n").unwrap();
    }

    /// Windows, transitions, animators, and what is written down of them.
    #[cfg(unix)]
    fn motion(dir: &std::path::Path) -> [String; 4] {
        [
            "window_animation_scale",
            "transition_animation_scale",
            "animator_duration_scale",
            "surface_still",
        ]
        .map(|name| {
            fs::read_to_string(dir.join(format!("set-{name}")))
                .map_or("null".into(), |text| text.trim().to_string())
        })
    }

    #[cfg(unix)]
    #[test]
    fn animations_are_off_while_a_phone_is_claimed_and_then_as_they_were() {
        let dir = pretend_dir("still");
        let phones = pretend(&dir);
        give_settings(&dir);
        let asks = || fs::read_to_string(dir.join("asks")).map_or(0, |text| text.lines().count());
        let ask = json!({"agent": "A", "id": "emulator-5554", "seconds": 60});
        phones.claim(&ask).unwrap();
        assert_eq!(motion(&dir), ["0", "0", "0", "1.0,0.5,null"]);
        let before = asks();
        phones.claim(&ask).unwrap();
        assert_eq!(asks(), before, "every later step costs nothing");
        phones.release("emulator-5554", "B");
        assert_eq!(motion(&dir)[0], "0", "only its holder lets it go");
        phones.release("emulator-5554", "A");
        assert_eq!(motion(&dir), ["1.0", "0.5", "null", "null"]);

        // What a person changes while an agent works is theirs.
        phones.claim(&ask).unwrap();
        fs::write(dir.join("set-window_animation_scale"), "2.0\n").unwrap();
        phones.release("emulator-5554", "A");
        assert_eq!(motion(&dir), ["2.0", "0.5", "null", "null"]);
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn animations_come_back_when_nobody_lets_the_phone_go() {
        let dir = pretend_dir("still-lost");
        let phones = pretend(&dir);
        give_settings(&dir);
        let was = ["1.0", "0.5", "null", "null"];
        let ask = json!({"agent": "A", "id": "emulator-5554", "seconds": 60});
        phones.claim(&ask).unwrap();
        phones.watch();
        assert_eq!(motion(&dir)[0], "0", "the claim still runs");
        let phone = phones.get("emulator-5554").expect("the phone");
        lock(&phone.state).claim.as_mut().unwrap().until = Instant::now();
        phones.watch();
        assert_eq!(motion(&dir), was, "the claim ran out");

        // Surface itself stops in the middle, and another one starts.
        phones.claim(&ask).unwrap();
        drop((phone, phones));
        let again = Phones::new(
            Adb::new(dir.join("adb").to_string_lossy()),
            Some(dir.join("store")),
        );
        again.look();
        again.watch();
        assert_eq!(motion(&dir), was, "from what is written on the phone");
        let _ = fs::remove_dir_all(dir);
    }

    /// A phone that slides its lock screen away, run by the real command.
    #[cfg(unix)]
    #[test]
    fn a_woken_phone_is_claimed_once_an_app_is_in_front() {
        let dir = pretend_dir("lock-screen");
        let phones = pretend(&dir);
        let wake = r#"*mWakefulness*WAKEUP*)
    input() { rm asleep; }
    wm() { :; }
    dumpsys() { case "$*" in
      power) [ -e asleep ] || echo mWakefulness=Awake;;
      "window displays") echo x >> tries
        if [ $(wc -l < tries) -lt 4 ]; then echo "mCurrentFocus=Window{1 u0 NotificationShade}"
        else echo "mCurrentFocus=Window{1 u0 org.chat/org.chat.Main}"; fi;;
    esac; }
    line="$*"; eval "${line#* shell }"; exit 0;;"#;
        change_adb(
            &dir,
            &[(
                "  *\"dumpsys window\"*)",
                &format!("  {wake}\n  *\"dumpsys window\"*)"),
            )],
        );
        let ask = json!({"agent": "A", "id": "emulator-5554", "seconds": 60});
        let tries = || fs::read_to_string(dir.join("tries")).map_or(0, |text| text.lines().count());
        phones.claim(&ask).unwrap();
        assert_eq!(tries(), 0, "a phone that is awake is not waited for");
        fs::write(dir.join("asleep"), "").unwrap();
        phones.claim(&ask).unwrap();
        assert_eq!(tries(), 4, "until the lock screen is gone, and no longer");
        let _ = fs::remove_dir_all(dir);
    }

    /// Change the stand-in to have a reader that answers each line it is sent.
    #[cfg(unix)]
    fn give_reader(dir: &std::path::Path, answers: &str) {
        let reader = format!(
            "*app_process*) echo 'surface ready'; while IFS= read -r q; do case \"$q\" in\n{answers}\nesac; done;;"
        );
        change_adb(dir, &[("*app_process*) exit 1;;", &reader)]);
    }

    #[cfg(unix)]
    #[test]
    fn the_screen_is_read_as_soon_as_a_window_is_in_front() {
        let dir = pretend_dir("no-window");
        let phones = pretend(&dir);
        give_reader(
            &dir,
            r#"tree) echo x >> asked; if [ $(wc -l < asked) -lt 4 ] || [ -e hangs ]; then echo "surface none"
  else echo 'surface ok <hierarchy><node text="Chats" enabled="true" bounds="[0,0][9,9]"></node></hierarchy>'; fi;;"#,
        );
        change_adb(
            &dir,
            &[(
                "  *monkey*)",
                "  *\"uiautomator dump\"*) echo x >> dumped;;\n  *monkey*)",
            )],
        );
        let phone = phones.get("emulator-5554").expect("the phone");
        assert!(phone.layers().unwrap().json().to_string().contains("Chats"));
        assert!(!dir.join("dumped").exists(), "the slow way is not taken");

        // An app that hangs as it starts never opens one.
        fs::write(dir.join("hangs"), "").unwrap();
        assert!(phone.layers().unwrap().all.is_empty());
        assert!(!dir.join("dumped").exists());
        let _ = fs::remove_dir_all(dir);
    }

    /// `é😀` is `w6nwn5iA` in base64.
    #[cfg(unix)]
    #[test]
    fn what_no_keyboard_has_is_put_in_the_field_once() {
        let dir = pretend_dir("accents");
        let phones = pretend(&dir);
        give_reader(
            &dir,
            r#""type w6nwn5iA") echo x >> typed; [ -e ends ] && exit; [ -e shut ] && echo "surface error no text field has the focus" || echo "surface ok ";;
  rest) echo "surface ok ";;"#,
        );
        let phone = phones.get("emulator-5554").unwrap();
        let write = || phone.act(&json!({"type": "type", "text": "é😀"}));
        let typed = || {
            fs::read_to_string(dir.join("typed"))
                .unwrap()
                .lines()
                .count()
        };
        let out = write();
        assert_eq!(out["ok"], true, "{out}");
        fs::write(dir.join("shut"), "").unwrap();
        let out = write();
        assert_eq!(out["ok"], false);
        assert!(
            out["detail"].as_str().unwrap().contains("no text field"),
            "{out}"
        );
        assert_eq!(typed(), 2);
        // One that ends may have done it, so it is not asked again.
        fs::write(dir.join("ends"), "").unwrap();
        let out = write();
        assert!(
            out["detail"].as_str().unwrap().contains("may or may not"),
            "{out}"
        );
        assert_eq!(typed(), 3);
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_look_after_a_touch_waits_for_another_screen() {
        let dir = pretend_dir("same-screen");
        let phones = pretend(&dir);
        // The old page stays for a while after a touch, as on a slow phone.
        give_reader(
            &dir,
            r#"tree) echo x >> trees; page=Old; [ -e turned ] && [ $(wc -l < trees) -gt 5 ] && page=New
  echo "surface ok <hierarchy><node package='org.chat' text='$page' enabled='true' bounds='[0,0][90,90]'></node></hierarchy>";;
  rest) echo "surface ok ";;"#,
        );
        let phone = phones.get("emulator-5554").expect("the phone");
        let look = || {
            phone.look().unwrap()["screen"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let trees = || {
            fs::read_to_string(dir.join("trees"))
                .unwrap()
                .lines()
                .count()
        };
        assert!(look().contains("Old"));
        assert!(
            look().contains("Old"),
            "nothing was done, so nothing is awaited"
        );
        assert_eq!(trees(), 2);
        assert_eq!(phone.act(&json!({"type": "back"}))["ok"], true);
        fs::write(dir.join("turned"), "").unwrap();
        assert!(look().contains("New"));

        // A touch that changes nothing is waited for once, and not for ever.
        assert_eq!(phone.act(&json!({"type": "back"}))["ok"], true);
        let began = Instant::now();
        assert!(look().contains("New"));
        assert!(began.elapsed() < SAME_LIMIT * 2);
        let before = trees();
        assert!(look().contains("New"));
        assert_eq!(trees(), before + 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_wait_ends_when_something_appears_or_goes() {
        let dir = pretend_dir("wait-until");
        let phones = pretend(&dir);
        // It loads, then it is ready. While `empty` is there, so is no window.
        give_reader(
            &dir,
            r#"tree) echo x >> trees; n=$(wc -l < trees); [ -e stay ] && n=1
  [ -e empty ] && { echo "surface ok <hierarchy><node bounds='[0,0][9,9]'></node></hierarchy>"; continue; }
  t=Ready; [ $n -lt 3 ] && t=Loading
  echo "surface ok <hierarchy><node package='org.chat' text='$t' enabled='true' bounds='[0,0][90,90]'></node></hierarchy>";;
  rest) echo "surface ok ";;"#,
        );
        let phone = phones.get("emulator-5554").expect("the phone");
        let wait = |more: Value| {
            let mut act = json!({"type": "wait"});
            let fields = act.as_object_mut().unwrap();
            fields.extend(more.as_object().unwrap().clone());
            let out = phone.act(&act);
            (
                out["ok"] == true,
                out["detail"].as_str().unwrap().to_owned(),
            )
        };
        let trees = || {
            let read = fs::read_to_string(dir.join("trees")).unwrap();
            read.lines().count()
        };
        let gone = wait(json!({"until": "gone", "query": {"label": "Loading"}}));
        assert_eq!(gone, (true, "Loading is gone".into()));
        assert_eq!(trees(), 3, "it ends as soon as it is gone");

        // Longer than a reading of the screen itself waits for something on it.
        let empty = EMPTY_LIMIT + Duration::from_millis(500);
        fs::write(dir.join("empty"), "").unwrap();
        let began = Instant::now();
        thread::scope(|scope| {
            scope.spawn(|| {
                sleep(empty);
                fs::remove_file(dir.join("empty")).unwrap();
            });
            assert!(wait(json!({"until": "gone", "query": {"label": "Loading"}})).0);
            assert!(began.elapsed() >= empty, "an empty screen tells nothing");
        });

        fs::write(dir.join("trees"), "").unwrap();
        let ready = wait(json!({"query": {"label": "Ready"}}));
        assert_eq!(ready, (true, "found Ready".into()));
        assert_eq!(trees(), 3, "it ends as soon as it is there");

        fs::write(dir.join("stay"), "").unwrap();
        let (ok, why) = wait(json!({"until": "visible", "query": {"label": "Ready"}, "ms": 300}));
        assert!(!ok && why.contains("did not appear in 0.3 s"), "{why}");
        let (ok, why) = wait(json!({"until": "gone", "query": {"label": "Loading"}, "ms": 300}));
        assert!(!ok && why.contains("still there"), "{why}");
        assert!(!wait(json!({"until": "gone"})).0, "of what?");
        assert!(!wait(json!({"until": "soon", "query": {"label": "x"}})).0);
        assert_eq!(wait(json!({"ms": 1})), (true, "waited".into()));
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn an_app_opens_by_its_name() {
        let dir = pretend_dir("by-name");
        let phones = pretend(&dir);
        give_reader(
            &dir,
            r#"apps) printf 'surface ok org.chat\tWhats Chat\tcom.google.android.gm\tGmail\ta.mail\tMail\tb.mail\tMail\t\n';;"#,
        );
        let phone = phones.get("emulator-5554").expect("the phone");
        let open = |app: &str| {
            let out = phone.act(&json!({"type": "open", "app": app}));
            let detail = out["detail"].as_str().unwrap_or_default().to_string();
            if out["ok"] == true {
                Ok(detail)
            } else {
                Err(detail)
            }
        };
        let opened = || fs::read_to_string(dir.join("opened")).unwrap_or_default();
        assert_eq!(open("whatschat").unwrap(), "opened org.chat");
        assert!(opened().contains("org.chat"), "{}", opened());
        let before = opened();
        assert!(open("Mail").unwrap_err().contains("more than one app"));
        assert!(open("Bank").unwrap_err().contains("no app on this phone"));
        assert_eq!(opened(), before, "nothing is opened on a guess");
        open("com.google.android.gm").unwrap();
        assert!(opened().contains("com.google.android.gm"));
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn claiming_a_known_phone_again_does_not_look_at_every_phone() {
        let dir = pretend_dir("reclaim");
        let phones = pretend(&dir);
        change_adb(
            &dir,
            &[(
                "devices) echo List;",
                "devices) echo x >> looks; echo List;",
            )],
        );
        let looks = || fs::read_to_string(dir.join("looks")).map_or(0, |text| text.lines().count());
        let ask = json!({"agent": "A", "id": "emulator-5554", "seconds": 60});
        phones.claim(&ask).unwrap();
        let first = looks();
        assert!(first > 0, "an unknown phone is looked for");
        // However slow this computer is, that look was just now.
        *lock(&phones.looked) = Some(Instant::now());
        phones.claim(&ask).unwrap();
        assert_eq!(looks(), first);
        phones
            .claim(&json!({"agent": "A", "id": "gone"}))
            .unwrap_err();
        assert!(looks() > first, "so is another unknown one");
        let before = looks();
        *lock(&phones.looked) = Instant::now().checked_sub(Duration::from_secs(6));
        phones.claim(&ask).unwrap();
        assert!(looks() > before, "an old list is not trusted");
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_claim_outlasts_a_lost_connection() {
        for real in [true, false] {
            let dir = pretend_dir(&format!("lost-{real}"));
            let phones = pretend(&dir);
            if real {
                change_adb(&dir, &[(r"Pixel_A\nSdk\n14", r"\nSM-S916B\n13")]);
            }
            let (on, running) = (dir.join("on"), dir.join("avd/hardware-qemu.ini.lock"));
            let lose = || {
                fs::remove_file(&on).unwrap();
                fs::remove_dir(&running).unwrap();
                phones.look();
                assert_eq!(phones.summary()["devices"], json!([]), "real: {real}");
            };
            let come_back = || {
                fs::write(&on, "").unwrap();
                fs::create_dir(&running).unwrap();
                phones.look();
            };
            let claim = |agent: &str| phones.claim(&json!({"agent": agent}));
            claim("first").unwrap();
            lose();
            phones.look();
            assert!(claim("second").is_err());
            come_back();
            assert!(claim("second").is_err(), "real: {real}");
            let phone = phones.get("emulator-5554").unwrap();
            assert_eq!(phone.summary()["claimed_by"], "first");
            assert_eq!(
                phone.act(&json!({"type": "back", "agent": "first"}))["ok"],
                true
            );

            lose();
            assert!(!phones.release("emulator-5554", "second"));
            assert!(phones.release("emulator-5554", "first"));
            come_back();
            assert!(claim("second").is_ok(), "real: {real}");
            fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_crash_is_caught_when_nobody_is_looking() {
        let dir = pretend_dir("unseen");
        let phones = pretend(&dir);
        assert_eq!(
            phones.watch(),
            Duration::from_millis(200),
            "no phone, no work"
        );
        let phone = phones.get("emulator-5554").expect("the phone");
        fs::remove_file(dir.join("on")).unwrap();
        *lock(&phones.looked) = Instant::now().checked_sub(Duration::from_secs(6));
        phones.watch();
        assert_eq!(phone.summary()["answering"], false);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_closed_phone_stays_closed() {
        let dir = pretend_dir("close");
        let phones = pretend(&dir);
        assert!(phones.get("emulator-5554").is_some());
        fs::remove_dir(dir.join("avd/hardware-qemu.ini.lock")).unwrap();
        fs::remove_file(dir.join("on")).unwrap();
        phones.look();
        assert_eq!(phones.summary()["devices"], json!([]));
        assert!(!dir.join("started").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_throwaway_phone_is_not_started_again() {
        for file in ["crash", "frozen"] {
            let dir = pretend_dir(&format!("once-{file}"));
            let phones = pretend(&dir);
            fs::write(dir.join("avd.throwaway"), "").unwrap();
            let phone = phones.get("emulator-5554").expect("the phone");
            if file == "crash" {
                fs::remove_file(dir.join("on")).unwrap();
            } else {
                fs::write(dir.join(file), "").unwrap();
            }
            for _ in 0..10 {
                phones.look();
                if let Some(at) = &mut lock(&phone.power).missing {
                    *at = at.checked_sub(REALLY_GONE).unwrap_or(*at);
                }
                if let Some(at) = &mut lock(&phone.state).silent {
                    *at = at.checked_sub(FROZEN).unwrap_or(*at);
                }
            }
            assert!(!dir.join("started").exists(), "{file}");
            assert_eq!(phone.summary()["answering"], false, "{file}");
            assert_eq!(phones.named("Pixel_A").is_some(), file == "frozen");
            fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_phone_that_cannot_start_is_left_alone_until_asked() {
        let dir = pretend_dir("broken");
        let phones = pretend(&dir);
        let phone = phones.get("emulator-5554").expect("the phone");
        fs::write(dir.join("broken"), "").unwrap();
        fs::remove_file(dir.join("on")).unwrap();
        look_until(&phones, &phone, "stopped");
        let starts = || {
            fs::read_to_string(dir.join("started"))
                .unwrap()
                .lines()
                .count()
        };
        assert_eq!(starts(), STARTS);
        let why = phone.summary()["stopped"].as_str().unwrap().to_string();
        assert!(why.contains("No disk space"), "{why}");
        phones.look();
        assert_eq!(starts(), STARTS, "it is not tried for ever");

        fs::remove_file(dir.join("broken")).unwrap();
        phone.restart().unwrap();
        look_until(&phones, &phone, "on");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_action_shows_who_did_what_and_where() {
        let phone = phone();
        let out = phone.act(
            &json!({"type": "tap", "x": 100, "y": 200, "name": "Send", "agent": "reply-check"}),
        );
        assert_eq!(out["ok"], true, "{out}");
        let now = phone.summary();
        assert_eq!(
            (now["actor"].as_str(), now["doing"].as_str()),
            (Some("reply-check"), Some("Tapping Send"))
        );
        assert_eq!(now["cursor"], json!({"x": 100.0, "y": 200.0}));

        phone.act(&json!({"type": "tap", "x": 1, "y": 1, "by": "You"}));
        assert_eq!(phone.summary()["actor"], "You");
        phone.act(&json!({"type": "back"}));
        assert_eq!(
            phone.summary()["actor"],
            "reply-check",
            "the phone still belongs to its agent"
        );
        assert_eq!(phone.log()["log"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn several_actions_run_in_a_row_and_stop_at_a_failure() {
        let phone = phone();
        let out = phone.act(&json!({"agent": "a", "actions": [{"type": "back"}, {"type": "tap", "x": 5, "y": 5}, {"type": "dance"}, {"type": "home"}]}));
        assert_eq!(
            (out["ok"].as_bool(), out["done"].as_u64()),
            (Some(false), Some(2)),
            "{out}"
        );
        assert_eq!(phone.summary()["actor"], "a");
        assert_eq!(phone.summary()["health"]["worked"], 2);
        assert_eq!(phone.act(&json!({"actions": []}))["ok"], false);
    }

    #[test]
    fn a_line_of_a_look_holds_until_the_screen_may_change() {
        let phone = phone();
        let look = || Look {
            number: 7,
            targets: vec![
                ((10.0, 20.0), "Message".into(), true),
                ((30.0, 40.0), "Send".into(), false),
            ],
            holds: true,
            ..Look::default()
        };
        let tap = |n: u64, look: u64| phone.act(&json!({"type": "tap", "n": n, "look": look}));
        assert_eq!(tap(1, 7)["ok"], false, "there was no look yet");
        lock(&phone.state).look = look();
        assert_eq!(tap(1, 6)["ok"], false, "an older look");
        lock(&phone.state).look = look();
        assert_eq!(tap(1, 7)["ok"], true);
        assert_eq!(phone.summary()["doing"], "Tapping Message");
        let moved = tap(2, 7);
        assert!(
            moved["detail"].as_str().unwrap().contains("look again"),
            "its keyboard can move every line: {moved}"
        );
        let write = |n: u64, look: u64| {
            phone.act(&json!({"type": "type", "n": n, "look": look, "text": "hi"}))
        };
        lock(&phone.state).look = look();
        assert_eq!(tap(1, 7)["ok"], true);
        assert_eq!(write(1, 7)["ok"], true, "it has the focus");
        assert_eq!(write(1, 7)["ok"], false, "only right after the touch");
        for wrong in [(1, 6), (2, 7)] {
            lock(&phone.state).look = look();
            assert_eq!(tap(1, 7)["ok"], true);
            assert_eq!(write(wrong.0, wrong.1)["ok"], false, "{wrong:?}");
        }
        lock(&phone.state).look = look();
        assert_eq!(tap(3, 7)["ok"], false);
        assert_eq!(tap(0, 7)["ok"], false);
    }

    #[test]
    fn a_wrong_action_fails_and_says_why() {
        let phone = phone();
        for (action, reason) in [
            (json!({"type": "dance"}), "unknown action dance"),
            (json!({"type": "tap"}), "needs a query"),
            (
                json!({"type": "tap", "x": 9000, "y": 1}),
                "outside the screen",
            ),
            (
                json!({"type": "swipe", "from": [1, 2]}),
                "needs from and to",
            ),
            (json!({"type": "scroll"}), "needs dy"),
            (
                json!({"type": "type", "text": "a\nb"}),
                "cannot hold a new line",
            ),
            (json!({"type": "open"}), "an app or a url"),
            (json!({"type": "key", "key": "power"}), "unknown key power"),
        ] {
            let out = phone.act(&action);
            assert_eq!(out["ok"], false, "{action}");
            assert!(
                out["detail"].as_str().unwrap().contains(reason),
                "{action}: {out}"
            );
        }
        assert_eq!(phone.summary()["failed"], true);
    }

    #[test]
    fn the_phone_itself_can_be_changed_like_any_other_action() {
        let phone = phone();
        let out = phone.act(&json!({"type": "display", "dark": true, "agent": "theme-check"}));
        assert_eq!(
            (out["ok"].as_bool(), out["detail"].as_str()),
            (Some(true), Some("dark mode on")),
            "{out}"
        );
        assert_eq!(phone.summary()["doing"], "Changing the display");
        assert_eq!(phone.log()["log"][0]["by"], "theme-check");

        // This stand-in is not an emulator, and only an emulator takes a place.
        let out = phone.act(&json!({"type": "location", "lat": 45.5, "lon": -73.57}));
        assert!(
            out["detail"]
                .as_str()
                .unwrap()
                .contains("only be set on an emulator"),
            "{out}"
        );
        let out = phone.act(&json!({"type": "erase_app", "app": "org.chat"}));
        assert!(
            out["detail"].as_str().unwrap().contains("cannot be undone"),
            "{out}"
        );
        assert_eq!(phone.summary()["health"]["failed"], 2);
    }

    /// Android says how long a password is, in dots, and Surface leaves those out.
    #[cfg(unix)]
    #[test]
    fn a_replaced_password_is_emptied_first() {
        let dir = pretend_dir("password");
        let phones = pretend(&dir);
        change_adb(
            &dir,
            &[(
                r#"  *"dumpsys window"*)"#,
                r#"  *uiautomator*) cat screen;;
  *"input "*) echo "$*" >> inputs;;
  *"dumpsys window"*)"#,
            )],
        );
        let phone = phones.get("emulator-5554").unwrap();
        // Deleting empties it at once.
        change_adb(
            &dir,
            &[(
                r#"  *"input "*) echo "$*" >> inputs;;"#,
                r#"  *"input "*) echo "$*" >> inputs; case "$*" in *DEL*) sed 's/•//g' screen > left; cat left > screen;; esac;;"#,
            )],
        );
        for (held, deletes) in [("•••", 3), ("", 0)] {
            let field = format!(
                r#"<hierarchy><node text="{held}" class="android.widget.EditText" password="true" clickable="true" enabled="true" focused="true" bounds="[0,100][900,200]" /></hierarchy>"#
            );
            fs::write(dir.join("screen"), field).unwrap();
            let _ = fs::remove_file(dir.join("inputs"));
            let out = phone.act(&json!({"type": "type", "text": "new", "replace": true}));
            assert_eq!(out["ok"], true, "{out}");
            let sent = fs::read_to_string(dir.join("inputs")).unwrap();
            let typed = sent.find("input text").expect("the new password");
            assert_eq!(sent[..typed].matches("DEL").count(), deletes, "{sent}");
            let shown = phone.layers().unwrap().json().to_string();
            assert!(!shown.contains('•'), "its length is nobody's business");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// The stand-in has a field of `before` characters in front of its cursor's
    /// line end and `after` characters behind it.
    #[cfg(unix)]
    #[test]
    fn a_long_text_of_several_lines_is_replaced_whole() {
        let dir = pretend_dir("long-text");
        let phones = pretend(&dir);
        change_adb(
            &dir,
            &[(
                r#"  *"dumpsys window"*)"#,
                r#"  *uiautomator*) n=$(($(cat before) + $(cat after))); t=$(printf "%${n}s" | tr ' ' x); h=; [ $n = 0 ] && t=Note h=Note
    echo "<hierarchy><node text='$t' hint='$h' class='android.widget.EditText' clickable='true' enabled='true' focused='true' bounds='[0,100][900,200]' /></hierarchy>";;
  *"input text"*) cat before after > typed_over;;
  *"input keyevent"*) f=before; case "$*" in *FORWARD_DEL*) f=after;; esac
    n=$(($(cat $f) - $(echo "$*" | tr ' ' '\n' | grep -c DEL))); [ $n -lt 0 ] && n=0; echo $n > $f;;
  *"dumpsys window"*)"#,
            )],
        );
        let phone = phones.get("emulator-5554").unwrap();
        for (before, after) in [("800", "0"), ("5", "700"), ("0", "0")] {
            fs::write(dir.join("before"), before).unwrap();
            fs::write(dir.join("after"), after).unwrap();
            let out = phone.act(&json!({"type": "type", "text": "new", "replace": true}));
            assert_eq!(out["ok"], true, "{out}");
            let left = fs::read_to_string(dir.join("typed_over")).unwrap();
            let left: Vec<_> = left.split_whitespace().collect();
            assert!(left.concat().trim_matches('0').is_empty(), "{left:?}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn typed_text_stays_out_of_the_log() {
        let phone = phone();
        assert_eq!(
            phone.act(&json!({"type": "type", "text": "48213"}))["ok"],
            true
        );
        assert!(!phone.log().to_string().contains("48213"));
    }

    #[test]
    fn notes_reach_the_agent_and_get_answered() {
        let phone = phone();
        assert!(phone.add_note(&json!({"text": "  "})).is_err());
        let note = phone
            .add_note(
                &json!({"text": "Too close to the edge", "by": "You", "target": {"name": "Send"}}),
            )
            .unwrap();
        let out = phone.act(&json!({"type": "back"}));
        assert_eq!(out["open_notes"], 1, "the next action tells the agent");
        phone
            .update_note(
                note["id"].as_u64().unwrap(),
                &json!({"done": true, "reply": "Moved it"}),
            )
            .unwrap();
        assert_eq!(phone.summary()["open_notes"], 0);
        assert_eq!(phone.notes()["notes"][0]["reply"], "Moved it");
        assert!(phone.update_note(99, &json!({})).is_err());
    }

    #[test]
    fn the_app_in_front_is_read_and_named() {
        let out = "  mCurrentFocus=Window{5c1 u0 org.telegram.messenger.web/org.telegram.ui.LaunchActivity}\n";
        assert_eq!(
            focused_app(out).as_deref(),
            Some("org.telegram.messenger.web")
        );
        assert_eq!(focused_app("  mCurrentFocus=null\n"), None);
        let seen = |focus: &str| {
            switching(&format!(
                "  mCurrentFocus={focus}\n  mFocusedApp=ActivityRecord{{b2 u0 org.chat/.Icon t65}}\n"
            ))
        };
        assert!(seen("null"), "nothing is drawn yet");
        assert!(seen("Window{a6 u0 org.home/org.home.Main}"));
        assert!(!seen("Window{a6 u0 org.chat/org.chat.Main}"));
        assert!(!seen("Window{a6 u0 NotificationShade}"));
        assert!(!switching("  mCurrentFocus=null\n  mFocusedApp=null\n"));
        assert_eq!(app_name("org.telegram.messenger.web"), "Telegram");
        assert_eq!(app_name("com.android.chrome"), "Chrome");
    }

    /// An Android SDK whose emulator only writes down which phone it was asked
    /// to start, on a computer whose free memory is the number in `free`. The
    /// phones One, Two and Three are made already, so nothing is written in the
    /// real home folder.
    #[cfg(unix)]
    fn pretend_sdk(dir: &std::path::Path) -> Phones {
        let make = r#"mkdir -p "$0/sdk/platform-tools" "$0/sdk/emulator" && cd "$0/sdk" && echo 0 > ../free
printf '#!/bin/sh\necho List\n' > platform-tools/adb
cat > emulator/emulator <<'END'
#!/bin/sh
[ "$1" = -list-avds ] && { printf 'One\nTwo\nThree\n'; exit 0; }
echo "$2" >> ../../started
exec sleep 30
END
chmod +x platform-tools/adb emulator/emulator"#;
        fs::create_dir_all(dir).unwrap();
        let made = std::process::Command::new("sh")
            .args(["-c", make])
            .arg(dir)
            .status()
            .unwrap();
        assert!(made.success());
        let adb = dir.join("sdk/platform-tools/adb");
        let mut phones = Phones::new(Adb::new(adb.to_string_lossy()), Some(dir.join("store")));
        let free = dir.join("free");
        phones.memory = Box::new(move |_| {
            let free_mb = fs::read_to_string(&free).ok()?.trim().parse().ok()?;
            Some(Memory {
                free_mb,
                total_mb: 16000,
            })
        });
        phones
    }

    #[cfg(unix)]
    fn set_free(dir: &std::path::Path, mb: u64) {
        fs::write(dir.join("free"), mb.to_string()).unwrap();
    }

    /// Whether a phone is on, starting, waiting or off, as the page is told.
    #[cfg(unix)]
    fn state_of(phones: &Phones, name: &str) -> String {
        let computer = phones.computer().unwrap();
        let phone = computer["phones"]
            .as_array()
            .unwrap()
            .iter()
            .find(|phone| phone["name"] == name)
            .unwrap_or_else(|| panic!("{name} is not listed: {computer}"));
        phone["state"].as_str().unwrap().to_string()
    }

    /// Wait for the emulators to have been asked for exactly these phones, in
    /// this order. They write it down a moment after they are started.
    #[cfg(unix)]
    fn started_are(dir: &std::path::Path, names: &str) {
        let read = || fs::read_to_string(dir.join("started")).unwrap_or_default();
        for _ in 0..200 {
            if read() == names {
                return;
            }
            sleep(Duration::from_millis(20));
        }
        panic!("started {:?}, not {names:?}", read());
    }

    #[cfg(unix)]
    fn end(phones: &Phones, dir: &std::path::Path) {
        for start in lock(&phones.starting).values_mut() {
            let _ = start.program.kill();
            let _ = start.program.wait();
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_start_waits_until_the_computer_has_memory() {
        let dir = pretend_dir("wait");
        let phones = pretend_sdk(&dir);
        set_free(&dir, sdk::ROOM_MB - 1);
        let held = phones.start(&json!({"name": "One"})).unwrap();
        assert!(
            matches!(&held, Start::Waiting(why) if why.contains("needs about")),
            "{held:?}"
        );
        assert_eq!(state_of(&phones, "One"), "waiting");
        assert!(phones.waiting("One").is_some());
        let again = phones.start(&json!({"name": "One"})).unwrap_err();
        assert!(again.contains("already waits"), "{again}");

        // `watch` runs all the time, and gives the phones that wait their turn.
        set_free(&dir, sdk::ROOM_MB);
        phones.watch();
        assert_eq!(state_of(&phones, "One"), "starting");
        assert_eq!(phones.waiting("One"), None);
        started_are(&dir, "One\n");
        end(&phones, &dir);
    }

    #[cfg(unix)]
    #[test]
    fn phones_that_wait_start_in_the_order_they_were_asked_for() {
        let dir = pretend_dir("order");
        let phones = pretend_sdk(&dir);
        phones.start(&json!({"name": "One"})).unwrap();
        // Three would fit on its own, and still goes behind the others.
        set_free(&dir, sdk::ROOM_MB);
        phones.start(&json!({"name": "Two"})).unwrap();
        let third = phones.start(&json!({"name": "Three"})).unwrap();
        assert_eq!(third, Start::Waiting("One waits before it".into()));

        // Room for one: the first gets it, and it is kept for it while it starts.
        phones.start_waiting();
        assert_eq!(state_of(&phones, "One"), "starting");
        assert_eq!(state_of(&phones, "Two"), "waiting");
        phones.start_waiting();
        assert_eq!(
            state_of(&phones, "Two"),
            "waiting",
            "One's memory is spoken for"
        );

        // Room for one more beside the one that is starting.
        set_free(&dir, sdk::ROOM_MB * 2);
        phones.start_waiting();
        assert_eq!(state_of(&phones, "Two"), "starting");
        assert_eq!(state_of(&phones, "Three"), "waiting");
        started_are(&dir, "One\nTwo\n");
        end(&phones, &dir);
    }

    #[cfg(unix)]
    #[test]
    fn only_so_many_phones_start_at_the_same_moment() {
        let dir = pretend_dir("at-once");
        let mut phones = pretend_sdk(&dir);
        phones.at_once = 1;
        set_free(&dir, sdk::ROOM_MB * 5);
        assert_eq!(phones.start(&json!({"name": "One"})), Ok(Start::Now));
        let held = phones.start(&json!({"name": "Two"})).unwrap();
        assert!(
            matches!(&held, Start::Waiting(why) if why.contains("are starting")),
            "{held:?}"
        );
        phones.start_waiting();
        assert_eq!(state_of(&phones, "Two"), "waiting");
        // One that failed makes room for the next.
        if let Some(start) = lock(&phones.starting).get_mut("One") {
            start.failed = Some("it ended".into());
        }
        phones.start_waiting();
        assert_eq!(state_of(&phones, "Two"), "starting");
        end(&phones, &dir);
    }

    /// An `ldconsole` that keeps its two instances in a file, and an `adb` that
    /// knows the one that is on by its address only.
    #[cfg(unix)]
    fn pretend_ldplayer(dir: &std::path::Path) -> Phones {
        let mut phones = pretend(dir);
        let make = r#"cd "$0" && rm on && printf '0,Shop,0,0,0,-1,-1,1080,2400,420\n1,Spare,0,0,0,-1,-1,1080,2400,420\n' > ld
cat > ldconsole.exe <<'END'
#!/bin/sh
cd "$(dirname "$0")"; echo "$*" >> asked-ld
case "$*" in
  list2) cat ld;;
  "launch --index 0") sed 's/^0,Shop,0,0,0/0,Shop,7,7,1/' ld > ld2; mv ld2 ld;;
  "quit --index 0") sed 's/^0,Shop,7,7,1/0,Shop,0,0,0/' ld > ld2; mv ld2 ld; rm -f on;;
  "copy --name "*) echo "2,$3,0,0,0,-1,-1,1080,2400,420" >> ld;;
esac
END
chmod +x ldconsole.exe"#;
        let made = std::process::Command::new("sh")
            .args(["-c", make])
            .arg(dir)
            .status();
        assert!(made.unwrap().success());
        change_adb(
            dir,
            &[
                ("emulator-5554", "127.0.0.1:5555"),
                (
                    "  devices)",
                    "  \"connect 127.0.0.1:5555\") touch on; exit 0;;\n  devices)",
                ),
                ("*\"emu avd path\") echo", "*\"emu avd path\") exit 1; echo"),
                (
                    "*\"emu avd name\") [ -e on ]; exit;;",
                    "*\"emu avd name\") exit 1;;",
                ),
            ],
        );
        phones.ldplayer = Some(LdPlayer::at(&dir.join("ldconsole.exe")));
        phones
    }

    #[cfg(unix)]
    #[test]
    fn an_ldplayer_instance_is_started_used_and_stopped_as_any_phone() {
        let dir = pretend_dir("ldplayer");
        let phones = pretend_ldplayer(&dir);
        phones.look();
        assert!(phones.named("Shop").is_none());
        assert_eq!(state_of(&phones, "Shop"), "off");
        let start = json!({"name": "Shop", "force": true});
        assert_eq!(phones.start(&start), Ok(Start::Now));
        phones.look();
        assert_eq!(state_of(&phones, "Shop"), "on");
        assert_eq!(state_of(&phones, "Spare"), "off");
        let phone = phones.named("Shop").expect("connected under its title");
        assert_eq!(phone.serial, "127.0.0.1:5555");
        assert!(phones.start(&start).unwrap_err().contains("already on"));
        assert!(phones.copy("Shop", "").unwrap_err().contains("off first"));

        phones.stop("Shop").unwrap();
        assert_eq!(state_of(&phones, "Shop"), "off");
        assert_eq!(phones.copy("Shop", "").as_deref(), Ok("Shop_2"));
        assert_eq!(state_of(&phones, "Shop_2"), "off");
        assert!(phones.copy("Shop", "Spare").is_err(), "the name is taken");
        assert!(phones.stop("Nobody").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_procedure_goes_on_where_it_stopped() {
        let dir = pretend_dir("procedure");
        let phones = pretend(&dir);
        change_adb(
            &dir,
            &[(
                "*monkey*) echo",
                "*monkey*) case \"$*\" in *second*) [ -e nosecond ] && { echo '** No activities found to run'; exit 1; };; esac; echo",
            )],
        );
        fs::write(dir.join("nosecond"), "").unwrap();
        phones.look();
        let opened = || {
            let text = fs::read_to_string(dir.join("opened")).unwrap_or_default();
            ["org.first", "org.second"]
                .map(|app| text.lines().filter(|line| line.contains(app)).count())
        };
        let steps =
            json!([{"type": "open", "app": "org.first"}, {"type": "open", "app": "org.second"}]);
        let keep = json!({"name": "morning", "actions": steps});
        phones.keep_procedure(&keep).unwrap();
        let run = |more: Value| {
            let mut value = json!({"phones": ["emulator-5554"], "agent": "test"});
            if let Some(from) = more.get("from") {
                value["from"] = from.clone();
            }
            phones.run_procedure("morning", &value).unwrap()
        };
        let out = run(json!({}));
        assert_eq!(out["phones"][0]["done"], 1, "{out}");
        assert!(
            word(&out["phones"][0], "detail").starts_with("step 2"),
            "{out}"
        );

        // Keeping the same steps again forgets nothing, and the first is not
        // done a second time.
        phones.keep_procedure(&keep).unwrap();
        fs::remove_file(dir.join("nosecond")).unwrap();
        assert_eq!(run(json!({}))["ok"], true);
        assert_eq!(opened(), [1, 1]);
        assert_eq!(run(json!({}))["ok"], true);
        assert_eq!(opened(), [1, 1], "it was through already");

        // Surface ended in the middle of step 2: it does not guess.
        let file = dir.join("store/procedures/morning.json");
        let text = fs::read_to_string(&file).unwrap();
        let cut = text.replace(r#""doing":false,"done":2"#, r#""doing":true,"done":1"#);
        assert_ne!(cut, text);
        fs::write(&file, cut).unwrap();
        let out = run(json!({}));
        assert!(
            word(&out["phones"][0], "detail").contains("may or may not"),
            "{out}"
        );
        assert_eq!(opened(), [1, 1]);
        assert_eq!(run(json!({"from": 2}))["ok"], true);
        assert_eq!(opened(), [1, 2]);

        // Other steps begin anew, and a name cannot leave the folder.
        phones
            .keep_procedure(&json!({"name": "morning", "actions": [steps[0]]}))
            .unwrap();
        assert_eq!(phones.procedure("morning").unwrap()["phones"], json!({}));
        assert!(phones
            .keep_procedure(&json!({"name": "../x", "actions": steps}))
            .is_err());
        assert!(phones
            .run_procedure("morning", &json!({"phones": "all", "from": 9}))
            .is_err());
        phones.forget_procedure("morning").unwrap();
        assert_eq!(phones.procedures(), json!({"procedures": []}));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_throwaway_phone_that_starts_slowly_is_not_taken_for_frozen() {
        let dir = pretend_dir("slow");
        let phones = pretend_sdk(&dir);
        let made = std::process::Command::new("sh")
            .args(["-c", "printf '#!/bin/sh\necho One\n' > \"$0\""])
            .arg(dir.join("sdk/platform-tools/adb"))
            .status();
        assert!(made.unwrap().success());
        let started = phones.start(&json!({"name": "One", "force": true, "once": true}));
        assert_eq!(started, Ok(Start::Now));
        started_are(&dir, "One\n");

        phones.check_start("emulator-5554", false);
        {
            let mut starting = lock(&phones.starting);
            let silent = &mut starting.get_mut("One").unwrap().silent;
            let since = silent.expect("it was seen to say nothing");
            *silent = since.checked_sub(FROZEN_START);
            assert!(silent.is_some());
        }
        phones.check_start("emulator-5554", false);
        assert_eq!(state_of(&phones, "One"), "starting");
        started_are(&dir, "One\n");

        // Nor is it given up as soon as another phone.
        phones
            .start(&json!({"name": "Two", "force": true}))
            .unwrap();
        for start in lock(&phones.starting).values_mut() {
            start.since = start.since.checked_sub(Duration::from_secs(600)).unwrap();
        }
        assert_eq!(state_of(&phones, "One"), "starting");
        assert_eq!(state_of(&phones, "Two"), "off");

        // Past its own limit it is given up, and the reason says how long it had.
        if let Some(start) = lock(&phones.starting).get_mut("One") {
            start.since = start.since.checked_sub(FIRST_START_LIMIT).unwrap();
        }
        assert_eq!(
            phones.start_problem("One").as_deref(),
            Some("It was not ready after 15 minutes")
        );
        end(&phones, &dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_forced_start_does_not_wait_and_a_waiting_one_can_be_taken_out() {
        let dir = pretend_dir("force");
        let phones = pretend_sdk(&dir);
        let held = phones.start(&json!({"name": "One"})).unwrap();
        assert!(matches!(held, Start::Waiting(_)), "{held:?}");
        let forced = phones.start(&json!({"name": "Two", "force": true}));
        assert_eq!(forced, Ok(Start::Now));
        assert_eq!(state_of(&phones, "Two"), "starting");

        phones.cancel("One").unwrap();
        assert_eq!(state_of(&phones, "One"), "off");
        assert!(phones.cancel("One").is_err(), "it waits no more");
        set_free(&dir, sdk::ROOM_MB * 3);
        phones.start_waiting();
        assert_eq!(
            state_of(&phones, "One"),
            "off",
            "a cancelled start stays off"
        );
        started_are(&dir, "Two\n");
        end(&phones, &dir);
    }
}
