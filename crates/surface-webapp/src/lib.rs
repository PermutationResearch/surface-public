//! Opens an app whose screens are web pages (Capacitor and the like) from its
//! APK or IPA. Only the web code runs, offline, in a Chrome of its own.
mod browser;
mod package;
mod session;
mod zip;

pub use package::{Package, MAX_PACKAGE};
pub use session::{Shot, Touch, WebApp};

/// What went wrong: the HTTP status it stands for, a word for programs, and
/// what to tell the person.
#[derive(Debug)]
pub struct Fault {
    pub status: u16,
    pub code: &'static str,
    pub detail: String,
}

impl Fault {
    pub(crate) fn new(status: u16, code: &'static str, detail: impl ToString) -> Self {
        Self {
            status,
            code,
            detail: detail.to_string(),
        }
    }
    pub(crate) fn package(detail: impl ToString) -> Self {
        Self::new(400, "INVALID_PACKAGE", detail)
    }
    pub(crate) fn action(detail: impl ToString) -> Self {
        Self::new(400, "INVALID_ACTION", detail)
    }
    pub(crate) fn browser(detail: impl ToString) -> Self {
        Self::new(503, "BROWSER_UNAVAILABLE", detail)
    }
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.detail)
    }
}

pub type Result<T> = std::result::Result<T, Fault>;
