//! Works towards a goal on real phones, one step at a time: look at the phone,
//! ask a model, check its answer against the rules, act. Phones are reached
//! through Surface's own HTTP service.
pub mod command;
pub mod model;
pub mod monitor;
pub mod resolve;
pub mod runner;
pub mod screen;
pub mod server;
pub mod sight;
pub mod step;
pub mod stop;
pub mod store;
pub mod surface;
pub mod voice;
pub mod web;
mod words;

use std::{
    fmt,
    sync::{Mutex, MutexGuard, PoisonError},
};

/// What holds after a panic is what was last written, so it stays usable.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why a step did not come to an end.
#[derive(Clone, Debug, PartialEq)]
pub enum Fail {
    /// Somebody told it to stop.
    Stopped,
    /// A service that is needed. `message` is for the operator's log, `shown` is
    /// what a customer may read. `fatal` marks what the same request will never
    /// get past, such as a wrong key: a person has to change something first.
    Service {
        message: String,
        fatal: bool,
        shown: Option<String>,
    },
    /// This program.
    Program(String),
}

impl Fail {
    pub fn service(message: impl Into<String>) -> Self {
        Fail::Service {
            message: message.into(),
            fatal: false,
            shown: None,
        }
    }

    pub fn fatal(message: impl Into<String>) -> Self {
        Fail::Service {
            message: message.into(),
            fatal: true,
            shown: None,
        }
    }

    /// The model does not want to do this.
    pub fn declined(who: &str) -> Self {
        Fail::Service {
            message: format!("{who} declined this task"),
            fatal: true,
            shown: Some("The model declined this task.".into()),
        }
    }

    pub fn shown(&self) -> &str {
        match self {
            Fail::Service {
                shown: Some(shown), ..
            } => shown,
            Fail::Service { .. } => {
                "A part of this service does not work now. The operator has the details."
            }
            _ => "The program failed at this step.",
        }
    }

    /// Whether the same thing can work a little later.
    pub fn passes(&self) -> bool {
        matches!(self, Fail::Service { fatal: false, .. })
    }
}

impl fmt::Display for Fail {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Fail::Stopped => "stopped",
            Fail::Service { message, .. } | Fail::Program(message) => message,
        })
    }
}

impl From<store::Refused> for Fail {
    fn from(refused: store::Refused) -> Self {
        Fail::Program(refused.message)
    }
}
