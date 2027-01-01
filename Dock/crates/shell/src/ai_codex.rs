//! Local Codex publishes a small set of turn lifecycle fields in its Windows
//! history index. Never fetch messages, titles, errors, tool input or raw IDs.
//! A missing index or a schema change disables this signal without fallback
//! to reading session files. An approval cannot be inferred from "inProgress".
use super::ai::{generation, Provider, Status};
use super::local_quota::{local_dir, plain};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, fs, ptr, thread};

// The bounded reverse rowid walk also bounds work when every recent row is
// a subagent. Keep the root check inside CASE rather than filtering in WHERE.
const TAIL: &CStr = c"SELECT rowid,
    CASE WHEN root_turn_id = turn_id THEN
        CASE status WHEN 'inProgress' THEN 1 WHEN 'completed' THEN 2 WHEN 'failed' THEN 3 ELSE 0 END
    ELSE 0 END, completed_at
    FROM thread_turns ORDER BY rowid DESC LIMIT 256";

#[link(name = "winsqlite3")]
unsafe extern "C" {
    fn sqlite3_open_v2(path: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
    fn sqlite3_prepare_v2(db: *mut c_void, sql: *const c_char, len: c_int, stmt: *mut *mut c_void, tail: *mut *const c_char) -> c_int;
    fn sqlite3_step(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_int64(stmt: *mut c_void, index: c_int) -> i64;
    fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
}

#[derive(Default)]
struct Snapshot {
    generation: u64,
    observed: i64,
    newest: i64,
    active: Vec<i64>,
    done: Vec<(i64, i64, Status)>,
}

impl Snapshot {
    fn changes(&self, previous: &Self) -> Vec<Status> {
        if self.generation != previous.generation || self.newest < previous.newest || !(0..=15).contains(&self.observed.saturating_sub(previous.observed)) {
            return Vec::new();
        }
        self.done
            .iter()
            .rev()
            .filter(|(row, at, _)| (*row > previous.newest || previous.active.contains(row)) && (0..=15).contains(&self.observed.saturating_sub(*at)))
            .map(|(_, _, kind)| *kind)
            .collect()
    }
}

fn read(path: &CStr, sql: &CStr) -> Option<Snapshot> {
    const READONLY: c_int = 0x1;
    const PRIVATECACHE: c_int = 0x40000;
    const ROW: c_int = 100;
    const DONE: c_int = 101;
    let mut db = ptr::null_mut();
    let mut stmt = ptr::null_mut();
    let mut result = Snapshot::default();
    // SAFETY: both inputs remain NUL-terminated through the call. SQLite
    // owns both handles. Always finalize before close, including on errors.
    // Null handles are legal for finalize/close. No callback or cross-thread use.
    unsafe {
        let mut ok = sqlite3_open_v2(path.as_ptr(), &mut db, READONLY | PRIVATECACHE, ptr::null()) == 0 && sqlite3_prepare_v2(db, sql.as_ptr(), -1, &mut stmt, ptr::null_mut()) == 0 && !stmt.is_null();
        if ok {
            loop {
                match sqlite3_step(stmt) {
                    ROW => {
                        let id = sqlite3_column_int64(stmt, 0);
                        result.newest = result.newest.max(id);
                        match sqlite3_column_int64(stmt, 1) {
                            1 => result.active.push(id),
                            2 => result.done.push((id, sqlite3_column_int64(stmt, 2), Status::Completed)),
                            3 => result.done.push((id, sqlite3_column_int64(stmt, 2), Status::Failed)),
                            _ => {}
                        }
                    }
                    DONE => break,
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
        }
        sqlite3_finalize(stmt);
        sqlite3_close(db);
        ok.then_some(result)
    }
}

fn poll() -> Option<Snapshot> {
    let home = env::var_os("CODEX_HOME").filter(|s| !s.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(env::var_os("USERPROFILE")?).join(".codex")))?;
    if !local_dir(&home) {
        return None;
    }
    // Do not bootstrap a WAL database or create missing sidecars. Only
    // observe a live index; release our connection before sleeping.
    let path = home.join("thread_history_1.sqlite");
    let live = |p: &std::path::Path| fs::symlink_metadata(p).ok().filter(|m| m.is_file() && plain(m) && m.len() > 0);
    let generation = live(&path)?.creation_time();
    live(&path.with_extension("sqlite-wal"))?;
    live(&path.with_extension("sqlite-shm"))?;
    let mut snapshot = read(&CString::new(path.to_str()?).ok()?, TAIL)?;
    snapshot.generation = generation;
    snapshot.observed = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    Some(snapshot)
}

pub(crate) fn watch(send: impl Fn(Status) + Send + 'static) {
    let _ = thread::Builder::new().name("codex-status".into()).spawn(move || {
        let mut previous = None;
        loop {
            let current = generation(Provider::Codex).and_then(|epoch| poll().map(|snapshot| (epoch, snapshot)));
            if let (Some((prev, old)), Some((epoch, now))) = (&previous, &current) {
                if prev == epoch {
                    for event in now.changes(old) {
                        if generation(Provider::Codex) == Some(*epoch) {
                            send(event);
                        }
                    }
                }
            }
            // A gap, disabled setting or failed read forces a silent baseline.
            previous = current;
            thread::sleep(Duration::from_secs(2));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(rows: &str, observed: i64) -> Snapshot {
        let sql = CString::new(format!("WITH thread_turns(rowid,turn_id,root_turn_id,status,completed_at) AS (VALUES {rows}) {}", TAIL.to_str().unwrap())).unwrap();
        let mut snapshot = read(c":memory:", &sql).unwrap();
        snapshot.observed = observed;
        snapshot
    }

    #[test]
    fn luma_codex_root_transition_fast_failure_and_dedup() {
        let before = sample("(1,1,1,'completed',99),(2,2,2,'inProgress',NULL)", 100);
        let after = sample("(1,1,1,'completed',99),(2,2,2,'completed',101),(3,3,2,'failed',101),(4,4,4,'failed',102),(5,5,5,'interrupted',102),(6,6,6,'inProgress',NULL)", 102);
        assert_eq!(after.changes(&before), [Status::Completed, Status::Failed]);
        assert!(after.changes(&after).is_empty());
    }

    #[test]
    fn luma_codex_ignores_history_sleep_replacement_and_unknown_schema() {
        let before = sample("(1,1,1,'inProgress',NULL)", 100);
        let mut after = sample("(1,1,1,'completed',83),(2,2,NULL,'failed',101)", 102);
        assert!(after.changes(&before).is_empty());
        after = sample("(1,1,1,'completed',119)", 120);
        assert!(after.changes(&before).is_empty());
        after = sample("(1,1,1,'completed',101)", 102);
        after.generation += 1;
        assert!(after.changes(&before).is_empty());
        assert!(read(c":memory:", TAIL).is_none());
    }
}
