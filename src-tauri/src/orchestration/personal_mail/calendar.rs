//! A bounded projection from the already adopted Mail calendar. Check
//! account routing and sync state on both sides of a local agenda listing.
use super::{Result, denied, projection::single_line};
use crate::{
    orchestration::{executor::EphemeralSecretFilter, store::now_ms},
    plugin::agent_mail::Agenda,
};
use reqwest::Url;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use taomni_mail_storage::agenda::{AgendaState, MailAgendaEvent};

const DAY: i64 = 86_400;
const MAX_EVENTS: usize = 32;
const MAX_ROWS: usize = 512;

pub(super) struct Window {
    days: u8,
    from: i64,
    until: i64,
}

impl Window {
    pub fn new(days: u8, now: i64) -> Result<Self> {
        if !matches!(days, 1 | 3 | 7) || !(1..8_639_999_000_000_000).contains(&now) {
            return Err(denied());
        }
        let from = now / 1000;
        Ok(Self {
            days,
            from,
            until: from + i64::from(days) * DAY,
        })
    }

    pub fn view(&self) -> Value {
        json!({"days":self.days,"fromMs":self.from*1000,"untilMs":self.until*1000})
    }

    pub fn execute(
        &self,
        base: &str,
        epoch: u64,
        mut read: impl FnMut(Agenda) -> Result<Value>,
    ) -> Result<Value> {
        let expected = origin(base)?;
        let first = read(Agenda::State)?;
        let synced = verify(base, &expected, &first, now_ms() / 1000)?;
        let events = read(Agenda::Upcoming(self.days))?;
        let last = read(Agenda::State)?;
        if first != last {
            return Err(denied());
        }
        let now = now_ms() / 1000;
        if verify(base, &expected, &last, now)? != synced || now < self.from || now >= self.until {
            return Err(denied());
        }
        self.project(events, synced, epoch)
    }

    fn project(&self, events: Value, synced: i64, epoch: u64) -> Result<Value> {
        if !events.as_array().is_some_and(|rows| rows.len() <= MAX_ROWS) {
            return Err(denied());
        }
        let rows: Vec<MailAgendaEvent> = serde_json::from_value(events).map_err(|_| denied())?;
        let filter = EphemeralSecretFilter::new(epoch, vec![]);
        let mut seen = BTreeSet::new();
        let mut items = Vec::new();
        let mut previous = None;
        let mut limited = false;
        for row in rows {
            let Some(start) = row.start else {
                // No trusted UTC instant for a floating time.
                limited = true;
                continue;
            };
            if row.all_day
                || start < self.from
                || start >= self.until
                || row.end.is_some_and(|end| end < start)
                || !single_line(&row.summary, 512, &filter)
                || row.uid.is_empty()
                || row.uid.len() > 512
                || row.instance.len() > 512
            {
                limited = true;
                continue;
            }
            if previous.is_some_and(|p| p > start) || !seen.insert((row.uid, row.instance)) {
                return Err(denied());
            }
            previous = Some(start);
            if items.len() == MAX_EVENTS {
                limited = true;
                continue;
            }
            items.push(json!({"title":row.summary,"startMs":start*1000}));
        }
        Ok(json!({"items":items,"limited":limited,"range":self.view(),"lastSyncMs":synced*1000}))
    }
}

fn origin(raw: &str) -> Result<url::Origin> {
    if raw.len() > 2048
        || raw.trim() != raw
        || raw.contains('\\')
        || raw.chars().any(char::is_control)
    {
        return Err(denied());
    }
    let url = Url::parse(raw).map_err(|_| denied())?;
    if url.scheme() != "https"
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(denied());
    }
    Ok(url.origin())
}

fn verify(base: &str, expected: &url::Origin, reply: &Value, now: i64) -> Result<i64> {
    let state: AgendaState = serde_json::from_value(reply.clone()).map_err(|_| denied())?;
    if state.last_error.is_some()
        || state.base_url.as_deref() != Some(base)
        || origin(state.collection_url.as_deref().ok_or_else(denied)?)? != *expected
    {
        return Err(denied());
    }
    state
        .last_sync
        .filter(|&t| t > 0 && t <= now && now - t <= 60 * DAY)
        .ok_or_else(denied)
}

#[cfg(test)]
#[path = "calendar_tests.rs"]
mod tests;
