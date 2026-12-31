//! Aggregate on the host inside the verified calendar read transaction.
//! Inspect only the numeric time columns, one record at a time. Neither
//! appointment metadata nor any individual times leave this module.
use super::{Connection, RpcError, unavailable};
use rusqlite::params;
use taomni_mail_api::local_calendar::{
    MAX_ENTRIES, MINUTE,
    availability::{Day, Summary, Window, valid_interval},
    valid_account,
};

type Result<T> = std::result::Result<T, RpcError>;

struct Bucket {
    day: i64,
    cursor: i64,
    until: i64,
    busy: u16,
}

impl Bucket {
    fn new(day: i64, window: Window) -> Self {
        Self {
            day,
            cursor: day + i64::from(window.from_minute) * MINUTE,
            until: day + i64::from(window.until_minute) * MINUTE,
            busy: 0,
        }
    }

    // Rows arrive in UTC start order. Only the part after the previous
    // intersection can extend the union of the half-open intervals.
    fn include(&mut self, start: i64, end: i64) -> Result<()> {
        let left = start.max(self.cursor);
        let right = end.min(self.until);
        if right > left {
            let elapsed = u16::try_from((right - left) / MINUTE).map_err(|_| unavailable())?;
            self.busy = self.busy.checked_add(elapsed).ok_or_else(unavailable)?;
            self.cursor = right;
        }
        Ok(())
    }
}

const TIMES: &str = "SELECT starts, ends, offset_minutes
    FROM device_calendar WHERE account = ?1 ORDER BY starts, ends LIMIT ?2";

pub(super) fn read(db: &Connection, account: &str, window: Window, now: i64) -> Result<Summary> {
    if db.is_autocommit() || !valid_account(account) || !window.current(now) {
        return Err(unavailable());
    }
    let mut buckets = Vec::with_capacity(usize::from(window.days));
    for i in 0..window.days {
        buckets.push(Bucket::new(window.date(i).ok_or_else(unavailable)?, window));
    }
    let mut query = db.prepare(TIMES).map_err(|_| unavailable())?;
    let times = query
        .query_map(params![account, MAX_ENTRIES as i64 + 1], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i16>(2)?,
            ))
        })
        .map_err(|_| unavailable())?;
    for (i, row) in times.enumerate() {
        let (start, end, offset) = row.map_err(|_| unavailable())?;
        if i >= MAX_ENTRIES || !valid_interval(start, end, offset) {
            return Err(unavailable());
        }
        // Stored offsets describe the original entry, not the chosen clock.
        for bucket in &mut buckets {
            bucket.include(start, end)?;
        }
    }
    let span = window.until_minute - window.from_minute;
    let mut rows = Vec::with_capacity(buckets.len());
    for b in buckets {
        rows.push(Day {
            day_ms: b.day,
            busy_minutes: b.busy,
            free_minutes: span.checked_sub(b.busy).ok_or_else(unavailable)?,
        });
    }
    let result = Summary { window, rows };
    if !result.matches(window, now) {
        return Err(unavailable());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::super::{Action, Outcome, database};
    use super::*;
    use taomni_mail_api::local_calendar::availability::DAY;

    const DAY_ZERO: i64 = 21_000 * DAY - 345 * MINUTE;
    fn window() -> Window {
        Window {
            first_day_ms: DAY_ZERO,
            offset_minutes: 345,
            days: 2,
            from_minute: 0,
            until_minute: 1440,
        }
    }
    fn fixture() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        database::schema(&db, true).unwrap();
        db
    }
    fn add(db: &Connection, account: &str, id: i32, at: i64, length: i64, offset: i32) {
        let uuid = format!("ae150111-aa12-4a41-967e-{id:012}");
        db.execute(
            "INSERT INTO device_calendar VALUES (?1,?2,'Private content',?3,?4,?5)",
            params![
                account,
                uuid,
                DAY_ZERO + at * MINUTE,
                DAY_ZERO + (at + length) * MINUTE,
                offset
            ],
        )
        .unwrap();
    }
    fn observed(db: &mut Connection, w: Window) -> Result<Summary> {
        let tx = db.transaction().unwrap();
        let reply = database::execute(
            &tx,
            "primary",
            &Action::Availability { window: w },
            DAY_ZERO,
        )?;
        let Outcome::Availability { summary } = reply else {
            return Err(unavailable());
        };
        tx.commit().unwrap();
        Ok(summary)
    }
    fn minutes(report: &Summary) -> Vec<(u16, u16)> {
        report
            .rows
            .iter()
            .map(|d| (d.busy_minutes, d.free_minutes))
            .collect()
    }

    #[test]
    fn r1396_selected_clock_clips_midnight_merges_nested_simultaneous_and_touching_ranges() {
        let mut db = fixture();
        for (id, at, length, offset) in [
            (1, -30, 45, -720),
            (2, 10, 45, 0),
            (3, 20, 15, 60),
            (4, 55, 30, 840),
            (5, 55, 30, -210),
            (6, 1420, 60, 0),
            (7, 1450, 15, 345),
            (8, 2880, 30, 345),
            (9, -60, 60, 345),
        ] {
            add(&db, "primary", id, at, length, offset);
        }
        add(&db, "another", 1, 110, 60, -210);
        let summary = observed(&mut db, window()).unwrap();
        assert_eq!(minutes(&summary), [(105, 1335), (40, 1400)]);
        let wire = serde_json::to_string(&summary).unwrap();
        for forbidden in [
            "Private",
            "primary",
            "ae150111",
            "title",
            "offset_minutes",
            "starts",
            "ends",
            "id\"",
        ] {
            assert!(!wire.contains(forbidden));
        }
        let mut query = db.prepare(TIMES).unwrap();
        assert_eq!(query.column_names(), ["starts", "ends", "offset_minutes"]);
        assert_eq!(
            query
                .query_map(params!["primary", 65], |_| Ok(()))
                .unwrap()
                .count(),
            9
        );
    }

    #[test]
    fn r1396_only_the_chosen_daily_minutes_contribute_including_a_single_minute_overlap() {
        let mut db = fixture();
        for (id, at, length) in [
            (1, 420, 60),
            (2, 451, 30),
            (3, 530, 15),
            (4, 540, 60),
            (5, 1440 + 470, 90),
            (6, 610, 120),
        ] {
            add(&db, "primary", id, at, length, 345);
        }
        let changed = |db: &Connection| {
            db.query_row("SELECT total_changes()", [], |r| r.get::<_, i64>(0))
                .unwrap()
        };
        let before = changed(&db);
        let w = Window {
            days: 3,
            from_minute: 480,
            until_minute: 540,
            ..window()
        };
        assert_eq!(
            minutes(&observed(&mut db, w).unwrap()),
            [(11, 49), (60, 0), (0, 60)]
        );
        assert_eq!(changed(&db), before);
    }

    #[test]
    fn r1396_extra_record_subminute_and_invalid_durations_or_offsets_abort_the_entire_report() {
        let mut db = fixture();
        for i in 0..MAX_ENTRIES {
            add(&db, "primary", i as i32, 120, 30, 345);
        }
        assert_eq!(
            minutes(&observed(&mut db, window()).unwrap()),
            [(30, 1410), (0, 1440)]
        );
        add(&db, "primary", 65, 1440 + 40, 15, 345);
        assert!(observed(&mut db, window()).is_err());
        for transform in [
            "starts=starts+30000",
            "ends=ends+30000",
            "ends=starts+60000",
            "offset_minutes=13",
            "offset_minutes=65536",
        ] {
            let mut db = fixture();
            add(&db, "primary", 1, 10, 15, 0);
            add(&db, "primary", 2, 1450, 30, 0);
            db.execute(
                &format!("UPDATE device_calendar SET {transform} WHERE starts>?1"),
                [DAY_ZERO + DAY],
            )
            .unwrap();
            assert!(observed(&mut db, window()).is_err());
        }
    }

    #[test]
    fn r1396_an_empty_owned_table_is_distinct_from_missing_storage_or_an_unbound_read() {
        let mut db = fixture();
        assert!(read(&db, "primary", window(), DAY_ZERO).is_err());
        assert_eq!(
            minutes(&observed(&mut db, window()).unwrap()),
            [(0, 1440), (0, 1440)]
        );
        let tx = db.transaction().unwrap();
        assert!(read(&tx, "../other", window(), DAY_ZERO).is_err());
        assert!(
            read(
                &tx,
                "primary",
                Window {
                    days: 0,
                    ..window()
                },
                DAY_ZERO
            )
            .is_err()
        );
        drop(tx);
        let mut missing = Connection::open_in_memory().unwrap();
        assert!(observed(&mut missing, window()).is_err());
    }
}
