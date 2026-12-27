//! Deterministically arrange the original autocommit UPDATE/read race on two
//! real local SQLite connections. No production pause, network or credentials.
use super::fixtures::{hotp_input, key};
use crate::{models::MfaCode, operations, store};
use rusqlite::{Connection, ffi};
use std::{
    ffi::{CStr, c_void},
    fs,
    path::PathBuf,
    sync::mpsc,
    thread,
    time::Duration,
};

struct Disposable(PathBuf);
impl Drop for Disposable {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

enum Event {
    SeparateRead,
    Finished(Result<MfaCode, String>),
}
struct Pause {
    event: mpsc::Sender<Event>,
    release: mpsc::Receiver<()>,
}

// SQLite invokes this per statement on the same thread as this connection.
// The test only delays the old, separate read, after its autocommit write.
// Patched UPDATE RETURNING does not execute such a separate SELECT at all.
unsafe extern "C" fn pause_separate_read(
    mask: u32,
    context: *mut c_void,
    statement: *mut c_void,
    _: *mut c_void,
) -> i32 {
    if mask != ffi::SQLITE_TRACE_STMT || context.is_null() || statement.is_null() {
        return 0;
    }
    // sqlite3_sql borrows the prepared statement owned by this callback;
    // the callback never calls back into a database operation or panics.
    let sql = unsafe { ffi::sqlite3_sql(statement.cast()) };
    if sql.is_null() {
        return 0;
    }
    let sql = unsafe { CStr::from_ptr(sql) }.to_bytes();
    let old_read = b"secret_ct, secret_nonce FROM mfa_accounts WHERE id = ?1";
    if sql.starts_with(b"SELECT ") && sql.windows(old_read.len()).any(|window| window == old_read) {
        let pause = unsafe { &*context.cast::<Pause>() };
        if pause.event.send(Event::SeparateRead).is_ok() {
            let _ = pause.release.recv_timeout(Duration::from_secs(20));
        }
    }
    0
}

// Unregister prior to dropping the boxed callback context, including unwinds.
struct TraceGuard {
    db: Connection,
    pause: Box<Pause>,
}
impl TraceGuard {
    fn install(&mut self) {
        let rc = unsafe {
            ffi::sqlite3_trace_v2(
                self.db.handle(),
                ffi::SQLITE_TRACE_STMT,
                Some(pause_separate_read),
                (&mut *self.pause as *mut Pause).cast(),
            )
        };
        assert_eq!(rc, ffi::SQLITE_OK);
    }
}
impl Drop for TraceGuard {
    fn drop(&mut self) {
        unsafe {
            ffi::sqlite3_trace_v2(self.db.handle(), 0, None, std::ptr::null_mut());
        }
    }
}

#[test]
fn hotp_advance_never_returns_another_connections_later_counter() {
    let dir =
        Disposable(std::env::temp_dir().join(format!("taomni-hotp-race-{}", uuid::Uuid::new_v4())));
    fs::create_dir(&dir.0).unwrap();
    let db = dir.0.join("mfa.db");
    let mut second = store::open_db(&db).unwrap();
    second
        .execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
        .unwrap();
    second.busy_timeout(Duration::from_secs(5)).unwrap();
    let id = operations::add(&mut second, &key(), &[hotp_input("Fixture")], false)
        .unwrap()
        .added
        .remove(0)
        .id;
    let first = Connection::open(&db).unwrap();
    first.busy_timeout(Duration::from_secs(5)).unwrap();
    let (event, events) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let first_id = id.clone();
    let worker = thread::spawn(move || {
        let mut guard = TraceGuard {
            db: first,
            pause: Box::new(Pause {
                event: event.clone(),
                release: released,
            }),
        };
        guard.install();
        let result = operations::hotp_next(&mut guard.db, &key(), &first_id);
        let _ = event.send(Event::Finished(result));
    });
    let (one, two) = match events
        .recv_timeout(Duration::from_secs(20))
        .expect("first operation or split read")
    {
        Event::SeparateRead => {
            // This is the old failure window: the first invocation has
            // already persisted counter=1, but has not yet retrieved its row.
            let two = operations::hotp_next(&mut second, &key(), &id);
            let _ = release.send(());
            let Event::Finished(one) = events
                .recv_timeout(Duration::from_secs(20))
                .expect("first operation completes")
            else {
                panic!("unexpected second read");
            };
            (one, two)
        }
        Event::Finished(one) => {
            // The fixed path has already committed its exact new row.
            let two = operations::hotp_next(&mut second, &key(), &id);
            (one, two)
        }
    };
    worker.join().unwrap();
    let (one, two) = (one.unwrap(), two.unwrap());
    assert_eq!(
        (one.counter, two.counter),
        (1, 2),
        "two successful advances must not return the later counter twice"
    );
    assert_eq!((one.code.as_str(), two.code.as_str()), ("287082", "359152"));
    assert_eq!(
        store::get_account(&second, &id).unwrap().unwrap().counter,
        2
    );
}
