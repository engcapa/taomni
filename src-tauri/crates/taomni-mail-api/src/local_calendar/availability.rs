//! Only day totals cross the authenticated stream. A fixed offset (not a
//! named time zone) applies to every selected local date, including DST days.
use super::MINUTE;
use serde::{Deserialize, Serialize};

pub const DAY: i64 = 1440 * MINUTE;
pub const MAX_DAYS: u8 = 7;
const EPOCH: std::ops::Range<i64> = 1_577_836_800_000..7_258_118_400_000;

fn valid_offset(offset: i16) -> bool {
    (-720..=840).contains(&offset) && offset % 15 == 0
}

pub fn valid_interval(start: i64, end: i64, offset: i16) -> bool {
    valid_offset(offset)
        && EPOCH.contains(&start)
        && start % MINUTE == 0
        && end % MINUTE == 0
        && end
            .checked_sub(start)
            .is_some_and(|n| matches!(n / MINUTE, 15 | 30 | 45 | 60 | 90 | 120))
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Window {
    /// UTC instant of local midnight, not midnight in the renderer's zone.
    pub first_day_ms: i64,
    pub days: u8,
    pub offset_minutes: i16,
    pub from_minute: u16,
    pub until_minute: u16,
}

impl Window {
    pub fn current(self, now: i64) -> bool {
        if !EPOCH.contains(&now)
            || !EPOCH.contains(&self.first_day_ms)
            || !(1..=MAX_DAYS).contains(&self.days)
            || !valid_offset(self.offset_minutes)
            || self.from_minute >= self.until_minute
            || self.until_minute > 1440
        {
            return false;
        }
        let offset = i64::from(self.offset_minutes) * MINUTE;
        let first = self.first_day_ms + offset;
        let today = (now + offset).div_euclid(DAY);
        first.rem_euclid(DAY) == 0
            && first.div_euclid(DAY) >= today - 30
            && first.div_euclid(DAY) + i64::from(self.days) - 1 <= today + 365
            && self.first_day_ms + i64::from(self.days) * DAY <= EPOCH.end
    }

    /// Callers also check current() before using a window.
    pub fn date(self, index: u8) -> Option<i64> {
        if index >= self.days || index >= MAX_DAYS {
            return None;
        }
        self.first_day_ms.checked_add(i64::from(index) * DAY)
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Day {
    pub day_ms: i64,
    pub busy_minutes: u16,
    pub free_minutes: u16,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Summary {
    pub window: Window,
    pub rows: Vec<Day>,
}

impl Summary {
    /// Reject a response for another window, including another offset that
    /// maps to the same set of hours, and partial or permuted reports.
    pub fn matches(&self, approved: Window, now: i64) -> bool {
        self.window == approved
            && approved.current(now)
            && self.rows.len() == usize::from(approved.days)
            && (0..approved.days).zip(&self.rows).all(|(i, row)| {
                approved.date(i) == Some(row.day_ms)
                    && row.busy_minutes.checked_add(row.free_minutes)
                        == Some(approved.until_minute - approved.from_minute)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_calendar::{Action, Request};
    use serde_json::json;

    const MIDNIGHT: i64 = 21_000 * DAY;
    fn window() -> Window {
        Window {
            first_day_ms: MIDNIGHT - 345 * MINUTE,
            offset_minutes: 345,
            days: 7,
            from_minute: 485,
            until_minute: 1055,
        }
    }

    #[test]
    fn r1396_offsets_use_the_approved_local_date_including_midnight_boundaries() {
        let w = window();
        for offset in [-720_i16, -210, 0, 345, 840] {
            let first = MIDNIGHT - i64::from(offset) * MINUTE;
            let scoped = Window {
                first_day_ms: first,
                offset_minutes: offset,
                ..w
            };
            assert!(scoped.current(first + 30 * DAY));
            assert!(!scoped.current(first + 31 * DAY));
            assert!(scoped.current(first - 359 * DAY));
            assert!(!scoped.current(first - 359 * DAY - 1));
            assert_eq!(scoped.date(6), Some(first + 6 * DAY));
            assert_eq!(scoped.date(7), None);
            let single = Window { days: 1, ..scoped };
            assert!(single.current(first - 365 * DAY));
            assert!(!single.current(first - 365 * DAY - 1));
        }
        for bad in [
            Window { days: 0, ..w },
            Window { days: 8, ..w },
            Window {
                from_minute: 1055,
                ..w
            },
            Window {
                until_minute: 1441,
                ..w
            },
            Window {
                first_day_ms: w.first_day_ms + 1,
                ..w
            },
            Window {
                first_day_ms: i64::MIN,
                ..w
            },
            Window {
                first_day_ms: i64::MAX,
                ..w
            },
            Window {
                offset_minutes: 344,
                ..w
            },
            Window {
                offset_minutes: 855,
                first_day_ms: MIDNIGHT - 855 * MINUTE,
                ..w
            },
        ] {
            assert!(!bad.current(MIDNIGHT));
        }
        assert!(!w.current(i64::MAX));
    }

    #[test]
    fn r1396_availability_is_read_only_and_rejects_hidden_calendar_fields() {
        let op = Action::Availability { window: window() };
        assert!(op.allowed(MIDNIGHT));
        assert!(!op.writes());
        let wire = json!({"accountId":"fixture","expiresAtMs":MIDNIGHT+60_000,"action":op});
        let request = serde_json::from_value::<Request>(wire.clone()).unwrap();
        assert!(request.current(MIDNIGHT));
        assert!(!request.current(MIDNIGHT + 60_000));
        for field in [
            "title",
            "id",
            "count",
            "calendar",
            "attendee",
            "includeEvents",
            "host",
            "token",
        ] {
            let mut bad = wire.clone();
            bad["action"]["window"][field] = json!("x");
            assert!(serde_json::from_value::<Request>(bad).is_err());
            let mut bad = wire.clone();
            bad["action"][field] = json!(true);
            assert!(serde_json::from_value::<Request>(bad).is_err());
        }
    }

    #[test]
    fn r1396_every_date_and_exact_minute_must_balance_and_match_the_original_window() {
        let w = window();
        let valid = Summary {
            window: w,
            rows: (0..7)
                .map(|i| Day {
                    day_ms: w.date(i).unwrap(),
                    busy_minutes: 570 - u16::from(i),
                    free_minutes: u16::from(i),
                })
                .collect(),
        };
        assert!(valid.matches(w, MIDNIGHT));
        assert!(!valid.matches(
            Window {
                from_minute: 484,
                until_minute: 1054,
                ..w
            },
            MIDNIGHT
        ));
        assert!(!valid.matches(w, MIDNIGHT + 32 * DAY));
        for n in 0..7 {
            let mut bad = valid.clone();
            match n {
                0 => {
                    bad.rows.pop();
                }
                1 => bad.rows.swap(0, 6),
                2 => bad.rows[6].day_ms += MINUTE,
                3 => bad.rows[6].busy_minutes += 1,
                4 => bad.rows[6].free_minutes = u16::MAX,
                5 => bad.rows.push(valid.rows[0].clone()),
                _ => bad.window.offset_minutes = 0,
            }
            assert!(!bad.matches(w, MIDNIGHT));
        }
        let mut polluted = json!(valid);
        polluted["rows"][0]["title"] = json!("secret");
        assert!(serde_json::from_value::<Summary>(polluted).is_err());
    }
}
