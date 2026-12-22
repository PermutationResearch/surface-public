//! Ends work that is going on in other threads, at once and from anywhere.
use crate::{lock, Fail};
use std::{
    collections::HashMap,
    ops::Deref,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

type Then = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct State {
    stopped: bool,
    next: u64,
    hooks: HashMap<u64, Then>,
}

/// Clones share one state. Once stopped it stays so.
#[derive(Clone, Default)]
pub struct Stop(Arc<(Mutex<State>, Condvar)>);

impl Stop {
    pub fn stop(&self) {
        let hooks = {
            let mut state = lock(&self.0 .0);
            state.stopped = true;
            std::mem::take(&mut state.hooks)
        };
        self.0 .1.notify_all();
        hooks.into_values().for_each(|hook| hook());
    }

    pub fn stopped(&self) -> bool {
        lock(&self.0 .0).stopped
    }

    pub fn check(&self) -> Result<(), Fail> {
        match self.stopped() {
            true => Err(Fail::Stopped),
            false => Ok(()),
        }
    }

    pub fn sleep(&self, time: Duration) -> Result<(), Fail> {
        let until = Instant::now() + time;
        let mut state = lock(&self.0 .0);
        while !state.stopped {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            state = match self.0 .1.wait_timeout(state, left) {
                Ok((state, _)) => state,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
        Err(Fail::Stopped)
    }

    /// Runs `hook` when this is stopped, or now if it is already. Dropping what
    /// comes back forgets it.
    pub fn then(&self, hook: impl FnOnce() + Send + 'static) -> Hook<'_> {
        let mut state = lock(&self.0 .0);
        let id = state.next;
        state.next += 1;
        if state.stopped {
            drop(state);
            hook();
        } else {
            state.hooks.insert(id, Box::new(hook));
        }
        Hook { stop: self, id }
    }

    /// One that also ends by itself, without ending this one.
    pub fn child(&self) -> Child<'_> {
        let stop = Stop::default();
        let mine = stop.clone();
        Child {
            stop,
            _hook: self.then(move || mine.stop()),
        }
    }
}

pub struct Hook<'a> {
    stop: &'a Stop,
    id: u64,
}

impl Drop for Hook<'_> {
    fn drop(&mut self) {
        lock(&self.stop.0 .0).hooks.remove(&self.id);
    }
}

pub struct Child<'a> {
    stop: Stop,
    _hook: Hook<'a>,
}

impl Deref for Child<'_> {
    type Target = Stop;
    fn deref(&self) -> &Stop {
        &self.stop
    }
}
