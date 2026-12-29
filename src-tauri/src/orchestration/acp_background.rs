//! A state_update replaces the whole background snapshot. An omitted list
//! cannot release the execution slot. Only counts leave the protocol actor.
use super::{Foreground, invalid};
use crate::orchestration::{
    adapters::{AcpActivity, AdapterEvent},
    contract::OrchestrationError,
};
use serde_json::Value;
use std::collections::BTreeSet;
const LIMIT: usize = 1024;

#[derive(Default)]
pub(super) struct Background {
    snapshot: Option<AcpActivity>,
    waiting: Option<AcpActivity>,
}

fn id(value: &Value) -> Result<&str, OrchestrationError> {
    value
        .as_str()
        .filter(|v| !v.trim().is_empty() && v.len() <= 1024 && !v.chars().any(char::is_control))
        .ok_or_else(invalid)
}

fn snapshot(list: &Value, session: &str) -> Result<AcpActivity, OrchestrationError> {
    if list.is_null() {
        return Ok(AcpActivity::default());
    }
    let entries = list
        .as_array()
        .filter(|v| v.len() <= LIMIT)
        .ok_or_else(invalid)?;
    let mut result = AcpActivity {
        reported: true,
        ..Default::default()
    };
    let mut keys = BTreeSet::new();
    for entry in entries {
        let kind = id(&entry["type"])?;
        let key = match kind {
            "terminal" => {
                result.terminals += 1;
                id(&entry["terminalId"])?
            }
            "tool_call" => {
                result.tool_calls += 1;
                id(&entry["toolCallId"])?
            }
            "subagent" => {
                let child = id(&entry["sessionId"])?;
                if child == session {
                    return Err(invalid());
                }
                result.subagents += 1;
                child
            }
            // Future types still describe work. They need no client-side
            // action, but must never make a non-empty list look empty.
            _ => {
                result.other += 1;
                continue;
            }
        };
        if !keys.insert((kind, key)) {
            return Err(invalid());
        }
    }
    Ok(result)
}

impl Background {
    #[cfg(target_os = "linux")]
    pub(super) fn current(&self) -> Option<AcpActivity> {
        self.snapshot.filter(|a| a.reported && !self.quiet())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn held(&self) -> Option<AcpActivity> {
        self.current().filter(|a| self.waiting == Some(*a))
    }

    pub(super) fn replace(
        &mut self,
        update: &Value,
        session: &str,
    ) -> Result<(), OrchestrationError> {
        self.snapshot = Some(snapshot(&update["background"], session)?);
        Ok(())
    }
    pub(super) fn quiet(&self) -> bool {
        // A newly created session may have no state yet. session/resume
        // already requires a live snapshot after replay.
        self.snapshot
            .is_none_or(|s| s.reported && s.terminals + s.tool_calls + s.subagents + s.other == 0)
    }
    pub(super) fn progress(&mut self, foreground: Foreground, events: &mut Vec<AdapterEvent>) {
        let held = foreground == Foreground::Idle && !self.quiet();
        let next = if held { self.snapshot } else { None };
        if self.waiting != next {
            self.waiting = next;
            events.push(AdapterEvent::AcpBackground { activity: next });
        }
    }
}
