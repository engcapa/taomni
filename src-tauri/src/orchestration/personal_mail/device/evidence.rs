//! Compare the exact approved event in both the host receipt and a new
//! authorized read. An uncertain mutation never results in an automatic retry.
use super::{Book, Choice, Effect, Pending, Result, Status, denied, unavailable};
use crate::orchestration::executor::EphemeralSecretFilter;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use taomni_mail_api::local_calendar::{Action as Rpc, Event, MAX_ENTRIES, Outcome};
use uuid::Uuid;

pub(super) fn safe(event: &Event, epoch: u64) -> bool {
    event.valid()
        && super::super::projection::single_line(
            &event.title,
            192,
            &EphemeralSecretFilter::new(epoch, vec![]),
        )
}

pub(super) fn visible(event: &Event) -> Value {
    json!({
        "title":event.title,"startMs":event.start_ms,
        "endMs":event.end_ms,"offsetMinutes":event.offset_minutes
    })
}

pub(super) fn entries(reply: Outcome, epoch: u64) -> Result<Vec<Choice>> {
    let Outcome::Entries { events } = reply else {
        return Err(denied());
    };
    let mut ids = BTreeSet::new();
    let mut titles = BTreeSet::new();
    if events.len() > MAX_ENTRIES
        || events
            .windows(2)
            .any(|rows| (rows[0].start_ms, &rows[0].id) >= (rows[1].start_ms, &rows[1].id))
        || events.iter().any(|event| {
            !safe(event, epoch)
                || !ids.insert(event.id.as_str())
                || !titles.insert((event.start_ms, event.end_ms, event.title.as_str()))
        })
    {
        return Err(denied());
    }
    Ok(events
        .into_iter()
        .map(|event| Choice {
            key: Uuid::new_v4().to_string(),
            event,
        })
        .collect())
}

impl Book {
    pub(super) fn view(&self) -> Value {
        Value::Array(
            self.events
                .iter()
                .map(|choice| {
                    let mut row = visible(&choice.event);
                    row["eventRef"] = json!(choice.key);
                    row
                })
                .collect(),
        )
    }
}

fn slot(id: &str, reply: Outcome) -> Result<Option<Event>> {
    match reply {
        Outcome::Missing {} => Ok(None),
        Outcome::Found { event } if event.valid() && event.id == id => Ok(Some(event)),
        _ => Err(denied()),
    }
}

pub(super) fn perform(
    account: &str,
    event: &Event,
    item: &Pending,
    prepare: impl FnOnce() -> Result<()>,
    mut call: impl FnMut(Rpc) -> Result<Outcome>,
) -> Result<Status> {
    if !event.valid() || !item.matches(account, event) {
        return Err(denied());
    }
    let get = || Rpc::Get {
        id: item.id().into(),
    };
    let previous = slot(item.id(), call(get())?)?;
    let write = match item.effect() {
        Effect::Create if previous.is_none() => Rpc::Create {
            event: event.clone(),
        },
        Effect::Remove if previous.as_ref() == Some(event) => Rpc::Remove {
            event: event.clone(),
        },
        _ => return Err(denied()),
    };
    prepare()?;
    let submitted = call(write)?;
    match (item.effect(), submitted) {
        (Effect::Create, Outcome::Created { event: receipt }) if &receipt == event => {
            if slot(item.id(), call(get())?)?.as_ref() != Some(event) {
                return Err(unavailable());
            }
            Ok(Status::Created)
        }
        (Effect::Remove, Outcome::Removed { id }) if id == event.id => {
            if slot(item.id(), call(get())?)?.is_some() {
                return Err(unavailable());
            }
            Ok(Status::Removed)
        }
        _ => Err(unavailable()),
    }
}

pub(super) fn recover(
    account: &str,
    item: &Pending,
    mut call: impl FnMut(Rpc) -> Result<Outcome>,
) -> Result<Status> {
    let get = || Rpc::Get {
        id: item.id().into(),
    };
    let first = slot(item.id(), call(get())?)?;
    if first != slot(item.id(), call(get())?)? {
        return Err(denied());
    }
    Ok(match first {
        None => Status::Missing,
        Some(event) if item.matches(account, &event) => Status::Present,
        Some(_) => Status::Changed,
    })
}
