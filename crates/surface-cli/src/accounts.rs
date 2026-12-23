//! How the accounts in another program's monitor are doing. Its database is only
//! read, and only totals leave here.
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::{
    env,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const DAY: f64 = 86_400.0;
const TOTALS: &str = "
    SELECT COUNT(*), COALESCE(SUM(CASE WHEN is_flagged THEN 1 ELSE 0 END), 0),
      COUNT(CASE WHEN last_checked >= ?1 AND health_score BETWEEN 0 AND 100 THEN 1 END),
      AVG(CASE WHEN last_checked >= ?1 AND health_score BETWEEN 0 AND 100 THEN health_score END)
    FROM accounts";

pub fn health() -> Value {
    match env::var_os("SURFACE_HEALTH_DB").filter(|path| !path.is_empty()) {
        None => json!({"state": "disabled"}),
        Some(path) => read(Path::new(&path)).unwrap_or_else(|_| json!({"state": "unavailable"})),
    }
}

fn read(path: &Path) -> rusqlite::Result<Value> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(path, flags)?;
    db.busy_timeout(Duration::from_millis(300))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let yesterday = now.unwrap_or_default().as_secs_f64() - DAY;
    db.query_row(TOTALS, [yesterday], |row| {
        let score = row.get::<_, Option<f64>>(3)?;
        Ok(json!({
            "state": "ready", "total": row.get::<_, i64>(0)?, "flagged": row.get::<_, i64>(1)?,
            "recent": row.get::<_, i64>(2)?, "score": score.map(|score| (score * 10.0).round() / 10.0),
        }))
    })
}
