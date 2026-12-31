//! A separate, single-use read decision. An approved list cannot request
//! totals and an approved window cannot produce deletion or list tokens.
use super::{Decision, Mode, Pending, Result, Rpc, Window, denied, now_ms};
use taomni_mail_api::local_calendar::{Outcome, availability::Summary};

pub(super) fn matches(decision: &Decision, mode: Mode, expected: Option<Window>, now: i64) -> bool {
    decision.mode() == mode
        && match (decision, expected) {
            (Decision::Availability(original), Some(live)) => {
                *original == live && live.current(now)
            }
            (Decision::Availability(_), None) | (_, Some(_)) => false,
            (_, None) => true,
        }
}

pub(super) fn read(
    window: Window,
    pending: Option<&Pending>,
    call: impl FnOnce(Rpc) -> Result<Outcome>,
) -> Result<Summary> {
    if pending.is_some() || !window.current(now_ms()) {
        return Err(denied());
    }
    let Outcome::Availability { summary } = call(Rpc::Availability { window })? else {
        return Err(denied());
    };
    if !summary.matches(window, now_ms()) {
        return Err(denied());
    }
    Ok(summary)
}

#[cfg(test)]
#[path = "availability_tests.rs"]
mod tests;
