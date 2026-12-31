//! Standalone local entries. The protocol deliberately has no CalDAV,
//! attendee, invitation, notification, URL, upload or recurrence fields.
//! Never turn a cached server event into a local entry or the reverse.
use serde::{Deserialize, Serialize};

pub const METHOD: &str = "mail/local-calendar";
pub mod availability;
pub const INITIAL_VERSION: &str = "0.1.62";
pub const VERSION: &str = "0.1.63";

pub fn supports(version: &str, availability: bool) -> bool {
    version == VERSION || !availability && version == INITIAL_VERSION
}
pub const MAX_ENTRIES: usize = 64;
pub const MAX_FRAME: u64 = 4096;
pub const MINUTE: i64 = 60_000;
pub const HORIZON: i64 = 365 * 24 * 60 * MINUTE;
pub const DIRECTORY: &str = "tmcalv01";
pub const DATABASE: &str = "calendar.db";
pub const APPLICATION_ID: i32 = 0x544d4341;

// One fixed top-level module data directory. Reserve all descendants
// against incoming restore paths, case aliases and future local sidecars.
pub fn reserved(relative: &str) -> bool {
    relative.split(['/', '\\', ':']).next().is_some_and(|s| {
        s.trim_end_matches([' ', '.'])
            .eq_ignore_ascii_case(DIRECTORY)
    })
}

pub fn event_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            14 => b == b'4',
            19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
            _ => b.is_ascii_digit() || matches!(b, b'a'..=b'f'),
        })
}

pub fn valid_account(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Event {
    pub id: String,
    pub title: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub offset_minutes: i16,
}

impl Drop for Event {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.id.zeroize();
        self.title.zeroize();
    }
}

impl Event {
    pub fn valid(&self) -> bool {
        let title = self.title.as_str();
        event_id(&self.id)
            && !title.is_empty()
            && title.len() <= 192
            && title.trim() == title
            && !title.contains(['<', '>', '\u{061c}', '\u{feff}'])
            && !title.chars().any(|c| {
                c.is_control()
                    || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}')
            })
            && !title.contains("://")
            && availability::valid_interval(self.start_ms, self.end_ms, self.offset_minutes)
    }

    pub fn can_create(&self, now: i64) -> bool {
        self.valid()
            && self
                .start_ms
                .checked_sub(now)
                .is_some_and(|delta| (MINUTE..=HORIZON).contains(&delta))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub account_id: String,
    pub expires_at_ms: i64,
    pub action: Action,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Action {
    List {},
    Availability { window: availability::Window },
    Get { id: String },
    Create { event: Event },
    Remove { event: Event },
}

impl Action {
    pub fn allowed(&self, now: i64) -> bool {
        match self {
            Self::List {} => true,
            Self::Availability { window } => window.current(now),
            Self::Get { id } => event_id(id),
            Self::Create { event } => event.can_create(now),
            Self::Remove { event } => event.valid(),
        }
    }
    pub fn writes(&self) -> bool {
        matches!(self, Self::Create { .. } | Self::Remove { .. })
    }
}

impl Request {
    pub fn current(&self, now: i64) -> bool {
        valid_account(&self.account_id)
            && self
                .expires_at_ms
                .checked_sub(now)
                .is_some_and(|n| (1..=60_000).contains(&n))
            && self.action.allowed(now)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reply {
    pub account_id: String,
    pub result: Outcome,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Outcome {
    Entries { events: Vec<Event> },
    Availability { summary: availability::Summary },
    Found { event: Event },
    Missing {},
    Created { event: Event },
    Removed { id: String },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_800_000_000_000;

    fn event() -> Event {
        Event {
            id: "ac18087d-168a-45b3-a6c6-f1cdcbc5a5ff".into(),
            title: "Device only".into(),
            start_ms: NOW + 30 * MINUTE,
            end_ms: NOW + 60 * MINUTE,
            offset_minutes: 345,
        }
    }

    #[test]
    fn r576_fixed_offset_event_has_a_strict_window_and_no_transport_fields() {
        let e = event();
        assert!(e.can_create(NOW));
        assert!(e.can_create(e.start_ms - MINUTE));
        assert!(e.can_create(e.start_ms - HORIZON));
        assert!(!e.can_create(e.start_ms - MINUTE + 1));
        assert!(!e.can_create(e.start_ms - HORIZON - 1));
        let value = json!({"accountId":"local","expiresAtMs":NOW+5000,"action":{"kind":"create","event":e}});
        let read = serde_json::from_value::<Request>(value.clone()).unwrap();
        assert!(read.current(NOW));
        assert!(!read.current(NOW + 5000));
        assert!(!read.current(NOW - 60000));
        for key in [
            "attendees",
            "alarmMinutes",
            "location",
            "href",
            "collectionUrl",
            "recurrence",
            "notify",
            "organizer",
            "sync",
        ] {
            let mut bad = value.clone();
            bad["action"]["event"][key] = json!(false);
            assert!(serde_json::from_value::<Request>(bad).is_err(), "{key}");
        }
        for key in [
            "host",
            "token",
            "account",
            "route",
            "calendarId",
            "path",
            "credentials",
            "approved",
        ] {
            let mut bad = value.clone();
            bad[key] = json!("extra");
            assert!(serde_json::from_value::<Request>(bad).is_err());
        }
        for title in [
            "",
            "\n",
            "bad\nline",
            " first",
            "https://example.test",
            "a\u{202e}b",
            "<b>",
        ] {
            let mut bad = e.clone();
            bad.title = title.into();
            assert!(!bad.valid(), "{title:?}");
        }
        for marker in '\u{2028}'..='\u{202e}' {
            let mut bad = e.clone();
            bad.title = format!("check{marker}in");
            assert!(!bad.valid(), "{marker:?}");
        }
        for time in [
            i64::MIN,
            i64::MAX,
            e.start_ms,
            e.end_ms + 1,
            e.end_ms + MINUTE,
        ] {
            let mut bad = e.clone();
            bad.end_ms = time;
            assert!(!bad.valid());
        }
    }

    #[test]
    fn r576_calendar_names_and_ids_are_local_only_and_opaque() {
        let mut e = event();
        for offset in [-721, -718, 1, 839, 841] {
            e.offset_minutes = offset;
            assert!(!e.valid());
        }
        for path in [
            "tmcalv01",
            "TMCALV01/test",
            "tmcalv01./other",
            "tmcalv01:stream",
            "tmcalv01\\file",
        ] {
            assert!(reserved(path), "{path}");
        }
        for path in [
            "tmcalv01.db",
            "attachments/tmcalv01/a",
            "tmp/tmcalv01",
            "other",
        ] {
            assert!(!reserved(path));
        }
        for bad in ["", "../other", "0:stream", "a@b", "a b"] {
            assert!(!valid_account(bad));
        }
        assert!(!event_id(&e.id.to_uppercase()));
        assert!(!event_id("00000000-0000-0000-0000-000000000000"));
    }
}
