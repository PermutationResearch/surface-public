//! Gives queued tasks to phones and takes them step by step. All it knows is in
//! the store: stop the program at any point and the next one goes on from there.
use crate::{
    lock,
    model::{Broken, Model, Settings},
    monitor::{self, Monitor},
    screen,
    sight::{Eyes, Finder, Reader},
    step::{step, ways_of, Context, Out, State, Status, Usage},
    stop::Stop,
    store::{Ask, End, Store, Task},
    surface::Surface,
    web::apart,
    Fail,
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

type MakeModel = Box<dyn Fn(Option<Value>) -> Result<Arc<dyn Model>, Fail> + Send + Sync>;

pub struct Options {
    pub store: Arc<Store>,
    pub surface: Arc<Surface>,
    /// The model for a customer, given their own settings if they have any.
    pub model: MakeModel,
    pub fast: Option<Arc<dyn Model>>,
    pub reader: Option<Reader>,
    pub eyes: Option<Eyes>,
    pub finder: Option<Finder>,
    /// Who says whether the account of a phone is in trouble.
    pub monitor: Option<Monitor>,
    /// How many phones work at the same time.
    pub parallel: usize,
    /// Whether the owner is asked before a step that sends, buys or deletes.
    pub asks: bool,
    /// How long a phone is kept for a person who has to do something on it.
    pub hold: Duration,
    pub tick: Duration,
    pub retry: Duration,
    pub settle: Duration,
    /// Ask before every step that counts, not only before the serious ones.
    pub ask_every: bool,
    pub log: Box<dyn Fn(&str) + Send + Sync>,
}

impl Options {
    pub fn new(store: Arc<Store>, surface: Arc<Surface>, model: MakeModel) -> Self {
        Options {
            store,
            surface,
            model,
            fast: None,
            reader: None,
            eyes: None,
            finder: None,
            monitor: None,
            parallel: 4,
            asks: true,
            hold: Duration::from_secs(15 * 60),
            tick: Duration::from_secs(1),
            retry: Duration::from_secs(1),
            settle: Duration::from_millis(400),
            ask_every: false,
            log: Box::new(|line| eprintln!("{line}")),
        }
    }
}

/// The model that a customer's settings name, else the default one.
pub fn models(default: Settings, eyes: bool) -> MakeModel {
    Box::new(move |own| {
        let settings = match own {
            Some(own) => Settings::read(&own).map_err(Fail::fatal)?,
            None => default.clone(),
        };
        settings
            .make(eyes, &|name| std::env::var(name).ok())
            .map(Arc::from)
    })
}

#[derive(Default)]
struct Now {
    /// The tasks that are worked on, each with what ends its wait.
    working: HashMap<String, Stop>,
    poked: bool,
    closing: bool,
}

struct Inner {
    with: Options,
    now: Mutex<Now>,
    /// Told whenever `now` changes.
    changed: Condvar,
    /// The kind of each phone: its model and version of Android.
    devices: Mutex<HashMap<String, String>>,
    /// Where Surface has the picture of how a task ended: the phone and the step.
    endings: Mutex<VecDeque<(String, String, u64)>>,
    /// Tasks whose phone is looked at for the end of a check.
    watched: Mutex<HashSet<String>>,
}

pub struct Runner {
    inner: Arc<Inner>,
    ticking: Mutex<Option<JoinHandle<()>>>,
}

fn agent_of(task: &str) -> String {
    format!("task {}", &task[..8.min(task.len())])
}

const FAILED: &str = "The program failed at this step.";
/// Surface keeps four pictures of each phone, and there are up to 100 phones.
const ENDINGS: usize = 400;
/// One warning can be about one phone. This many are about what the order does.
const WARNINGS: usize = 3;
const RUNNING: &[&str] = &["running"];

impl Runner {
    pub fn new(with: Options) -> Result<Runner, String> {
        // Surface lets a claim last an hour at most.
        if with.hold.is_zero() || with.hold > Duration::from_secs(55 * 60) {
            return Err("A phone is held for a person for up to 55 minutes.".into());
        }
        let inner = Inner {
            with,
            now: Mutex::default(),
            changed: Condvar::new(),
            devices: Mutex::default(),
            endings: Mutex::default(),
            watched: Mutex::default(),
        };
        Ok(Runner {
            inner: Arc::new(inner),
            ticking: Mutex::default(),
        })
    }

    pub fn start(&self) -> Result<(), Fail> {
        let mut ticking = lock(&self.ticking);
        // Two that look for work could give one phone to two tasks.
        if ticking.is_none() {
            self.inner.with.store.recover()?;
            let inner = Arc::clone(&self.inner);
            *ticking = Some(thread::spawn(move || inner.run()));
        }
        Ok(())
    }

    /// Looks for work now.
    pub fn poke(&self) {
        self.inner.poke();
    }

    /// Called after the store was told: ends a wait for the model at once.
    pub fn stop_task(&self, id: &str) {
        let stop = lock(&self.inner.now).working.get(id).cloned();
        if let Some(stop) = stop {
            stop.stop();
        }
    }

    /// How many phones work at the same time.
    pub fn at_once(&self) -> usize {
        self.inner.with.parallel
    }

    pub fn has_ending(&self, task: &str) -> bool {
        lock(&self.inner.endings).iter().any(|(id, ..)| id == task)
    }

    /// What the phone showed when a task ended without a result.
    pub fn ending(&self, task: &str) -> Result<Option<Vec<u8>>, Fail> {
        let known = lock(&self.inner.endings);
        let found = known.iter().find(|(id, ..)| id == task).cloned();
        drop(known);
        match found {
            Some((_, serial, step)) => self.inner.with.surface.ending(&serial, step),
            None => Ok(None),
        }
    }

    pub fn free_task(&self, task: &Task) {
        let working = lock(&self.inner.now).working.contains_key(&task.id);
        if let (Some(serial), false) = (&task.serial, working) {
            self.inner.free(&task.id, serial);
        }
    }

    pub fn close(&self) {
        let stops: Vec<Stop> = {
            let mut now = lock(&self.inner.now);
            now.closing = true;
            now.working.values().cloned().collect()
        };
        self.inner.changed.notify_all();
        stops.iter().for_each(Stop::stop);
        if let Some(ticking) = lock(&self.ticking).take() {
            let _ = ticking.join();
        }
        let mut now = lock(&self.inner.now);
        while !now.working.is_empty() {
            now = self
                .inner
                .changed
                .wait(now)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

impl Inner {
    fn log(&self, line: &str) {
        (self.with.log)(line);
    }

    fn closing(&self) -> bool {
        lock(&self.now).closing
    }

    fn poke(&self) {
        lock(&self.now).poked = true;
        self.changed.notify_all();
    }

    /// The claim runs out by itself when Surface cannot be told.
    fn free(&self, task: &str, serial: &str) {
        let _ = self.with.surface.release(serial, &agent_of(task));
    }

    /// Longer than the slowest answer of a model, and than the wait for a person.
    fn claim_seconds(&self) -> u64 {
        (self.with.hold.as_secs() + 60).max(900)
    }

    fn hold_until(&self) -> i64 {
        self.with.store.now() + self.with.hold.as_millis() as i64
    }

    fn run(self: Arc<Self>) {
        loop {
            {
                let mut now = lock(&self.now);
                if now.closing {
                    return;
                }
                now.poked = false;
            }
            match catch_unwind(AssertUnwindSafe(|| self.look_for_work())) {
                Ok(Ok(())) => {}
                Ok(Err(why)) => self.log(&why.to_string()),
                Err(_) => self.log("looking for work broke"),
            }
            let until = Instant::now() + self.with.tick;
            let mut now = lock(&self.now);
            while !now.poked && !now.closing {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                now = match self.changed.wait_timeout(now, left) {
                    Ok((now, _)) => now,
                    Err(poisoned) => poisoned.into_inner().0,
                };
            }
        }
    }

    fn look_for_work(self: &Arc<Self>) -> Result<(), Fail> {
        let Options {
            store,
            surface,
            parallel,
            ..
        } = &self.with;
        for task in store.holding()? {
            if task.hold_until <= store.now() {
                // The owner can answer in this very moment, which is as good.
                if task.status != "waiting" {
                    store.let_go(&task.id)?;
                } else if !store.expire(&task.id)? {
                    continue;
                }
                if let Some(serial) = &task.serial {
                    self.free(&task.id, serial);
                }
            } else if task.status == "needs_person" && screen::is_for_person(task.reason.as_deref())
            {
                self.watch(task);
            }
        }
        // How a run ended could not be written down, as on a full disk. One that is
        // starting is known as worked on first, and one that ends well is not
        // running any more by the time it no longer is.
        for task in store.running()? {
            // One that is cut off by closing goes on after the next start.
            let lost = {
                let now = lock(&self.now);
                !now.closing && !now.working.contains_key(&task.id)
            };
            if lost {
                let end = End {
                    reason: Some(FAILED),
                    ..End::default()
                };
                store.go(&task.id, RUNNING, "needs_person", end)?;
            }
        }
        let queued = store.queued()?;
        let busy: HashSet<String> = lock(&self.now).working.keys().cloned().collect();
        if queued.is_empty() || busy.len() >= *parallel {
            return Ok(());
        }
        let found = match surface.phones() {
            Ok(found) => found,
            Err(why) => {
                self.log(&format!("phones: {why}"));
                for task in &queued {
                    store.stuck(&task.id, "the phones cannot be reached now")?;
                }
                return Ok(());
            }
        };
        let word = |value: &Value| {
            value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned)
        };
        for phone in &found {
            let kind = format!("{} {}", word(&phone.model), word(&phone.android));
            lock(&self.devices).insert(phone.id.clone(), kind);
        }
        let on = |serial: &String| {
            found
                .iter()
                .any(|phone| phone.answering && phone.id == *serial)
        };
        let held = Mutex::new(store.held()?);
        // All at once: a hundred phones that are claimed one by one start late.
        // The first phone of each is picked here, so that who came first chooses.
        thread::scope(|scope| {
            let mut taking = 0;
            for task in &queued {
                if busy.len() + taking >= *parallel {
                    break;
                }
                if busy.contains(&task.id) {
                    continue;
                }
                let eligible = store.eligible(task)?;
                let fits: Vec<String> = eligible
                    .iter()
                    .filter(|serial| on(serial))
                    .cloned()
                    .collect();
                let why = if !fits.is_empty() {
                    "waiting for a phone to be free"
                } else if !eligible.is_empty() {
                    "waiting for a phone that is on"
                } else if !store.phones_of(task.customer)?.is_empty() {
                    "waiting for a matching phone"
                } else {
                    "you have no phone yet"
                };
                if let Some(first) = pick(&held, &fits) {
                    taking += 1;
                    let held = &held;
                    scope.spawn(move || {
                        if let Err(why) = self.take(task, first, &fits, held, why) {
                            self.log(&format!("task {}: {why}", task.id));
                        }
                    });
                } else {
                    store.stuck(&task.id, why)?;
                }
            }
            Ok(())
        })
    }

    fn take(
        self: &Arc<Self>,
        task: &Task,
        first: String,
        fits: &[String],
        held: &Mutex<HashSet<String>>,
        why: &str,
    ) -> Result<(), Fail> {
        let Options { store, surface, .. } = &self.with;
        let mut next = Some(first);
        while let Some(serial) = next {
            // One that cannot be claimed is somebody else's for now.
            if surface
                .claim(
                    &serial,
                    &agent_of(&task.id),
                    self.claim_seconds(),
                    &Stop::default(),
                )
                .is_err()
            {
                next = pick(held, fits);
                continue;
            }
            // Known as worked on before it runs, so that a stop always reaches it.
            let stop = Stop::default();
            let closing = {
                let mut now = lock(&self.now);
                if !now.closing {
                    now.working.insert(task.id.clone(), stop.clone());
                }
                now.closing
            };
            let started = if closing {
                Ok(false)
            } else {
                store.start(&task.id, &serial)
            };
            if !matches!(started, Ok(true)) {
                self.leave(&task.id);
                self.free(&task.id, &serial);
                return started.map(drop).map_err(Fail::from);
            }
            let (inner, id) = (Arc::clone(self), task.id.clone());
            thread::spawn(move || {
                inner.work_safely(&id, &serial, &stop);
                inner.leave(&id);
                // Whoever stopped it since its last step left the phone to this.
                let task = inner.with.store.get(&id);
                if task.is_ok_and(|task| ["paused", "cancelled"].contains(&&*task.status)) {
                    inner.free(&id, &serial);
                }
                inner.poke();
            });
            return Ok(());
        }
        Ok(store.stuck(&task.id, why)?)
    }

    fn leave(&self, id: &str) {
        lock(&self.now).working.remove(id);
        self.changed.notify_all();
    }

    fn work_safely(&self, id: &str, serial: &str, stop: &Stop) {
        let why = match catch_unwind(AssertUnwindSafe(|| self.work(id, stop))) {
            Ok(Ok(())) => return,
            Ok(Err(why)) => why.to_string(),
            Err(_) => "it broke".into(),
        };
        self.log(&format!("task {id}: {why}"));
        let end = End {
            reason: Some(FAILED),
            ..End::default()
        };
        if let Err(why) = self.with.store.go(id, RUNNING, "needs_person", end) {
            self.log(&format!("task {id}: {why}"));
        }
        self.free(id, serial);
    }

    /// Stop, unless the owner has stopped it first. The phone is kept for a while
    /// when a person has to do something on this very screen.
    fn settle(&self, task: &Task, status: Status, text: &str, keep: bool) -> Result<(), Fail> {
        let hold = if keep { self.hold_until() } else { 0 };
        let (to, end) = match status {
            Status::Done => (
                "done",
                End {
                    result: Some(text),
                    hold,
                    reason: None,
                },
            ),
            Status::Failed => (
                "failed",
                End {
                    reason: Some(text),
                    hold,
                    result: None,
                },
            ),
            Status::NeedsPerson => (
                "needs_person",
                End {
                    reason: Some(text),
                    hold,
                    result: None,
                },
            ),
        };
        if let (Some(serial), "failed" | "needs_person") = (&task.serial, to) {
            // While the task still counts as running: the next one changes the
            // screen, and an owner who cancels now has to get the phone back.
            let agent = agent_of(&task.id);
            match self.with.surface.gave_up(serial, &agent, text) {
                Ok(Some(step)) => {
                    let mut endings = lock(&self.endings);
                    endings.retain(|(id, ..)| *id != task.id);
                    endings.push_back((task.id.clone(), serial.clone(), step));
                    if endings.len() > ENDINGS {
                        endings.pop_front();
                    }
                }
                Ok(None) => {}
                Err(why) => self.log(&format!("task {}: no picture of its end: {why}", task.id)),
            }
        }
        let moved = self.with.store.go(&task.id, RUNNING, to, end)?;
        if moved && to == "needs_person" {
            self.heed(&task.id)?;
        }
        if let (Some(serial), true) = (&task.serial, !moved || !keep) {
            self.free(&task.id, serial);
        }
        Ok(())
    }

    /// Go on by itself once a person has done what this screen asked for. Only
    /// the phone is looked at here, and nothing on it is touched.
    fn watch(self: &Arc<Self>, task: Task) {
        if !lock(&self.watched).insert(task.id.clone()) {
            return;
        }
        let inner = Arc::clone(self);
        thread::spawn(move || {
            let gone = catch_unwind(AssertUnwindSafe(|| inner.check_ends(&task)));
            lock(&inner.watched).remove(&task.id);
            match gone {
                Ok(Ok(true)) => inner.poke(),
                Ok(Ok(false)) => {}
                Ok(Err(why)) => inner.log(&format!("task {}: {why}", task.id)),
                Err(_) => inner.log(&format!("task {}: watching its phone broke", task.id)),
            }
        });
    }

    fn check_ends(&self, task: &Task) -> Result<bool, Fail> {
        let store = &self.with.store;
        let serial = task.serial.as_deref().unwrap_or_default();
        let none = Stop::default();
        let (mut met, mut clear) = (false, 0);
        loop {
            thread::sleep(self.with.tick * 2);
            let now = store.get(&task.id)?;
            // Someone answered, or the phone was let go.
            if self.closing() || now.status != "needs_person" || now.hold_until <= store.now() {
                return Ok(false);
            }
            let surface = &self.with.surface;
            let (look, layers) = match (surface.look(serial, &none), surface.tree(serial, &none)) {
                (Ok(look), Ok(layers)) => (look, layers),
                _ => continue,
            };
            let lines = screen::read_lines(&look.screen);
            if screen::for_person(lines.iter().map(|line| line.name.as_str()), &layers).is_some() {
                (met, clear) = (true, 0);
                continue;
            }
            // A check that only a picture shows cannot be seen to end here.
            if !met || lines.iter().all(|line| line.name.is_empty()) {
                continue;
            }
            // Between two pages of a check there is a moment without one.
            clear += 1;
            if clear >= 3 {
                store.ask(task.customer, &task.id, Ask::Resume)?;
                return Ok(true);
            }
        }
    }

    /// Stop the other phones of an order before all of them run into the same
    /// warning. Those at work let go of their phone themselves.
    fn heed(&self, id: &str) -> Result<(), Fail> {
        let warnings = [screen::CHECKED, monitor::FLAGGED];
        let paused = self.with.store.pause_rest(id, &warnings, WARNINGS)?;
        for task in &paused {
            if let Some(stop) = lock(&self.now).working.get(&task.id) {
                stop.stop();
            } else if let Some(serial) = &task.serial {
                // It waited for its owner, with its phone kept for it.
                self.free(&task.id, serial);
            }
        }
        Ok(())
    }

    /// Why the account of this task is for a person now. Whoever resumes the task
    /// has looked at what was known when it stopped, so only something newer stops
    /// it again.
    fn account_trouble(&self, task: &Task) -> Result<Option<&'static str>, Fail> {
        let (Some(monitor), Some(account)) = (&self.with.monitor, &task.account) else {
            return Ok(None);
        };
        let (why, at) = match monitor.warning(account) {
            Ok(None) => return Ok(None),
            Ok(Some(at)) => (monitor::FLAGGED, at),
            Err(error) => {
                self.log(&format!("account monitor: {error}"));
                (monitor::UNREADABLE, 0)
            }
        };
        let seen = self.with.store.last_stop(&task.id, why)?;
        Ok(seen.is_none_or(|seen| at > seen).then_some(why))
    }

    fn work(&self, id: &str, stop: &Stop) -> Result<(), Fail> {
        let store = &self.with.store;
        let mut failures = 0;
        while !self.closing() {
            let task = store.get(id)?;
            let serial = task.serial.as_deref().unwrap_or_default();
            if task.status != "running" {
                if task.status != "waiting" {
                    self.free(id, serial);
                }
                return Ok(());
            }
            if task.steps >= task.max_steps {
                return self.settle(
                    &task,
                    Status::Failed,
                    &format!("not done after {} steps", task.steps),
                    false,
                );
            }
            if task.spent_ms >= task.max_ms {
                let minutes = (task.max_ms as f64 / 60_000.0).round();
                return self.settle(
                    &task,
                    Status::Failed,
                    &format!("not done after {minutes} minutes of work"),
                    false,
                );
            }
            let from = Instant::now();
            // What was begun, for when no answer comes back.
            let mut begun: Option<(String, i64)> = None;
            let why = match self.step(&task, serial, stop, from, &mut begun) {
                Ok(true) => return Ok(()),
                Ok(false) => {
                    failures = 0;
                    continue;
                }
                Err(_) if stop.stopped() => continue,
                Err(why) => why,
            };
            failures += 1;
            let (state, event) =
                begun.map_or((task.state.clone(), None), |(state, n)| (state, Some(n)));
            store.spend(id, &state, Usage::default(), ms(from), 0)?;
            match event {
                Some(n) => store.outcome(n, "unknown, the phone did not answer")?,
                None => drop(store.say(id, "problem", why.shown(), None)?),
            }
            self.log(&format!("task {id}: {why}"));
            // A program that failed is not on the screen, so its phone goes back
            // at once.
            if !why.passes() || failures >= 6 {
                return self.settle(&task, Status::NeedsPerson, why.shown(), false);
            }
            let wait = (self.with.retry * 2u32.pow(failures)).min(Duration::from_secs(60));
            // When it is stopped, the task itself says what is next.
            let _ = stop.sleep(wait.mul_f64(apart()));
        }
        Ok(())
    }

    /// Whether this was the last step.
    fn step(
        &self,
        task: &Task,
        serial: &str,
        stop: &Stop,
        from: Instant,
        begun: &mut Option<(String, i64)>,
    ) -> Result<bool, Fail> {
        let Options { store, surface, .. } = &self.with;
        let id = task.id.as_str();
        let approved = store.approved(id)?;
        let agent = agent_of(id);
        if surface.claim(serial, &agent, self.claim_seconds(), stop)? {
            let why = "The phone is locked. Unlock it, then resume the task.";
            self.settle(task, Status::NeedsPerson, why, true)?;
            return Ok(true);
        }
        if let Some(why) = self.account_trouble(task)? {
            self.settle(task, Status::NeedsPerson, why, false)?;
            return Ok(true);
        }
        let device = lock(&self.devices).get(serial).cloned();
        let own = store.model_of(task.customer)?;
        let model = (self.with.model)(own).unwrap_or_else(|why| Arc::new(Broken(why)));
        let past = store.past(id)?;
        let state: State =
            serde_json::from_str(&task.state).map_err(|error| Fail::Program(error.to_string()))?;
        let context = Context {
            goal: &task.goal,
            past: &past,
            approved: approved.as_ref().map(|(_, proposal)| proposal),
            asks: self.with.asks,
            surface,
            model: &*model,
            fast: self.with.fast.as_deref(),
            reader: self.with.reader.as_ref(),
            eyes: self.with.eyes.as_ref(),
            finder: self.with.finder.as_ref(),
            serial,
            agent: &agent,
            stop,
            settle: self.with.settle,
            ask_every: self.with.ask_every,
            notes_for: &|app| Ok(store.notes_for(task.customer, app, device.as_deref())?),
        };
        let mut begin = |text: &str, reached: &State| {
            // The last look at what the owner wants before the phone is touched.
            if self.closing() || store.get(id)?.status != "running" {
                return Ok(false);
            }
            if let Some((approval, _)) = &approved {
                if !store.use_up(approval)? {
                    return Ok(false);
                }
            }
            // Saved first, so that a crash cannot make a planned move twice.
            let state = write(reached)?;
            store.spend(id, &state, Usage::default(), 0.0, 0)?;
            *begun = Some((state, store.say(id, "step", text, None)?));
            Ok(true)
        };
        let (out, state, usage) = step(&context, state, &mut begin)?;
        let steps = i64::from(matches!(out, Out::Step { .. }));
        store.spend(id, &write(&state)?, usage, ms(from), steps)?;
        match out {
            Out::Left => Ok(false),
            Out::Step { text, outcome } => {
                match begun {
                    Some((_, n)) => store.outcome(*n, &outcome)?,
                    None => {
                        if let Some((approval, _)) = &approved {
                            store.use_up(approval)?;
                        }
                        store.say(id, "step", &text, Some(&outcome))?;
                    }
                }
                Ok(false)
            }
            Out::Propose { proposal, picture } => {
                store.propose(id, &proposal, picture.as_deref(), self.hold_until())?;
                Ok(false)
            }
            Out::End(status, text) => {
                // A plain command, which asked no model, has nothing to teach one.
                let asked = state.calls.fast + state.calls.strong > 0;
                if let (Status::Done, true, Some(device)) = (status, asked, &device) {
                    store.learn(task.customer, device, &task.goal, &ways_of(&state.route))?;
                }
                self.settle(task, status, &text, status == Status::NeedsPerson)?;
                Ok(true)
            }
        }
    }
}

/// The first of these phones that nobody has, which is then taken.
fn pick(held: &Mutex<HashSet<String>>, fits: &[String]) -> Option<String> {
    let mut held = lock(held);
    let free = fits.iter().find(|serial| !held.contains(*serial))?;
    held.insert(free.clone());
    Some(free.clone())
}

fn ms(from: Instant) -> f64 {
    from.elapsed().as_secs_f64() * 1000.0
}

fn write(state: &State) -> Result<String, Fail> {
    serde_json::to_string(state).map_err(|error| Fail::Program(error.to_string()))
}
