//! What an account monitor, which is another program, says about an account. Its
//! database is only read. A warning is for a person: nothing here gets round it.
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// The same words for every account, so that their phones are shown together.
pub const FLAGGED: &str =
    "The account monitor warns about this phone's account. Check the account, then resume the task.";
pub const UNREADABLE: &str =
    "The account monitor cannot be read, so nobody knows whether this account is fine. Check it, then resume the task.";

pub struct Monitor(PathBuf);

impl Monitor {
    pub fn new(database: impl Into<PathBuf>) -> Self {
        Monitor(database.into())
    }

    /// When an account that is flagged got its latest warning, in milliseconds.
    /// None for one that is fine, not known there, or flagged for a trifle.
    pub fn warning(&self, account: &str) -> Result<Option<i64>, String> {
        read(&self.0, account).map_err(|why| format!("{}: {why}", self.0.display()))
    }
}

fn read(database: &Path, account: &str) -> rusqlite::Result<Option<i64>> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(database, flags)?;
    db.busy_timeout(Duration::from_millis(300))?;
    // It also flags an account for remarks of low severity, such as that it was
    // told too little. Those are no reason to stop.
    let sql = "SELECT (SELECT MAX(value ->> 'detected_at') FROM json_each(signals) WHERE value ->> 'severity' <> 'low')
               FROM accounts WHERE account_id = ? AND is_flagged";
    let latest = db.query_row(sql, [account], |row| row.get::<_, Option<f64>>(0));
    Ok(latest.optional()?.flatten().map(|at| (at * 1000.0) as i64))
}
