//! Stable ACP v2, protocol revision 4d273392. A prompt reply acknowledges
//! insertion. Only a matching live foreground transition can end a turn.
use super::*;

#[path = "acp_background.rs"]
mod background;
#[path = "acp_entities.rs"]
mod entities;
#[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
#[path = "acp_output.rs"]
pub(super) mod output;
#[cfg(target_os = "linux")]
#[path = "acp_active_replay.rs"]
mod recovery;
#[cfg(target_os = "linux")]
pub(super) use entities::Retained;
pub(super) use entities::Selection;
#[cfg(target_os = "linux")]
#[path = "acp_interrupt.rs"]
mod interrupt;
#[cfg(target_os = "linux")]
pub(super) use interrupt::Interruption;

#[derive(Default)]
pub(super) struct State {
    #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
    output: Option<output::Capture>,
    pub(super) stdio: bool,
    opening: Option<Opening>,
    #[cfg(target_os = "linux")]
    recovery: recovery::Replay,
    #[cfg(target_os = "linux")]
    history: recovery::History,
    foreground: Foreground,
    turn: Option<Turn>,
    failed: bool,
    background: background::Background,
    entities: entities::Entities,
    closing: Option<u64>,
    closed: bool,
}

struct Opening {
    rpc: u64,
    session: Option<String>,
    resume: bool,
    replay: bool,
    snapshot: bool,
}

#[derive(Default, PartialEq, Clone, Copy)]
enum Foreground {
    #[default]
    Idle,
    Running,
    Waiting,
    Unknown,
}

#[derive(Default)]
struct Turn {
    #[cfg(target_os = "linux")]
    interrupt: interrupt::Interrupt,
    inserted: Option<String>,
    observed: Option<String>,
    started: bool,
    running_sent: bool,
    ended: Option<String>,
}

fn nonempty(v: &Value) -> Option<&str> {
    v.as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 1024)
}

fn invalid() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::EffectUnknown,
        false,
        "orch.error.acpUnsynchronized",
    )
}

pub(super) fn initialize(res: &Value) -> Result<bool, OrchestrationError> {
    if nonempty(&res["info"]["name"]).is_none()
        || nonempty(&res["info"]["version"]).is_none()
        || !res["capabilities"]["session"].is_object()
        || res.get("agentCapabilities").is_some()
        || res.get("agentInfo").is_some()
    {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.acpVersionMismatch",
        ));
    }
    Ok(res
        .pointer("/capabilities/session/mcp/stdio")
        .is_some_and(Value::is_object))
}

pub(super) fn permission(params: &Value) -> Option<(&str, &str)> {
    if params.get("toolCall").is_some() || params["subject"]["type"] != "tool_call" {
        return None;
    }
    let title = nonempty(&params["title"])?;
    let id = nonempty(&params["subject"]["toolCall"]["toolCallId"])?;
    Some((title, id))
}

impl State {
    pub(super) fn begin(
        &mut self,
        id: u64,
        method: &str,
        params: &Value,
        bound: Option<&str>,
    ) -> Result<(), OrchestrationError> {
        if self.failed || self.opening.is_some() || self.closing.is_some() || self.closed {
            return Err(invalid());
        }
        #[cfg(target_os = "linux")]
        self.validate_open(method, params)?;
        match method {
            "session/resume" | "session/new" => {
                if bound.is_some() {
                    return Err(invalid());
                }
                let replay = method == "session/resume";
                let session = if replay {
                    Some(
                        nonempty(&params["sessionId"])
                            .ok_or_else(invalid)?
                            .to_owned(),
                    )
                } else {
                    None
                };
                self.opening = Some(Opening {
                    rpc: id,
                    session,
                    resume: replay,
                    replay,
                    snapshot: false,
                });
            }
            "session/close" => {
                if bound.is_none() || bound != nonempty(&params["sessionId"]) {
                    return Err(invalid());
                }
                #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
                self.clear_text();
                self.closing = Some(id);
            }
            "session/prompt" => {
                if !self.background.quiet()
                    || bound.is_none()
                    || bound != nonempty(&params["sessionId"])
                    || self.foreground != Foreground::Idle
                    || self.turn.is_some()
                {
                    return Err(invalid());
                }
                #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
                if let Some(output) = &mut self.output {
                    output.begin(id);
                }
                self.turn = Some(Turn::default());
            }
            _ => {}
        }
        Ok(())
    }

    // Called on the reader before it delivers the response. Notifications
    // following the response cannot repair a missing synchronization barrier.
    pub(super) fn complete_open(
        &mut self,
        id: u64,
        result: &Value,
    ) -> Result<Option<String>, OrchestrationError> {
        if self.closing == Some(id) {
            if self.foreground != Foreground::Idle || !result.is_object() || self.failed {
                self.failed = true;
                return Err(invalid());
            }
            self.closed = true;
            self.turn = None;
            return Ok(None);
        }
        if self.opening.as_ref().is_none_or(|o| o.rpc != id) {
            return Ok(None);
        }
        let opening = self.opening.take().unwrap();
        if self.failed
            || !result.is_object()
            || opening.replay
            || (opening.resume && !opening.snapshot)
            || (!opening.resume && nonempty(&result["sessionId"]).is_none())
        {
            self.failed = true;
            return Err(invalid());
        }
        let returned = nonempty(&result["sessionId"]);
        if result.get("sessionId").is_some() && returned.is_none()
            || returned
                .zip(opening.session.as_deref())
                .is_some_and(|(a, b)| a != b)
        {
            self.failed = true;
            return Err(invalid());
        }
        #[cfg(target_os = "linux")]
        self.complete_recovery()?;
        Ok(Some(
            returned
                .map(String::from)
                .or(opening.session)
                .ok_or_else(invalid)?,
        ))
    }

    pub(super) fn observe(
        &mut self,
        params: &Value,
        bound: Option<&str>,
    ) -> Result<(), OrchestrationError> {
        let session = nonempty(&params["sessionId"]).ok_or_else(invalid)?;
        let update = &params["update"];
        let kind = nonempty(&update["sessionUpdate"]).ok_or_else(invalid)?;
        // Child updates never become events or foreground state for the
        // parent. Each replay barrier is scoped to its own session.
        let root = self
            .opening
            .as_ref()
            .and_then(|open| open.session.as_deref())
            .or(bound);
        let new_session = self.opening.as_ref().is_some_and(|open| !open.resume);
        if let Some(root) =
            root.or_else(|| (new_session && kind == "state_update").then_some(session))
        {
            if session != root && !self.entities.child_of(root, session) {
                #[cfg(target_os = "linux")]
                self.entities.foreign_session()?;
                // A frame for a foreign session cannot claim, replace or
                // advance the root, even before the first accepted update.
                return Ok(());
            }
            let resuming = self.opening.as_ref().is_some_and(|open| open.resume);
            self.entities.bind(root, resuming)?;
            self.entities.observe(session, update)?;
        }
        if let Some(open) = &mut self.opening {
            if open.session.as_deref().is_some_and(|sid| sid != session) {
                return Ok(());
            }
            #[cfg(target_os = "linux")]
            self.recovery.observe(
                open.replay,
                kind,
                update,
                self.entities.protecting_background(),
            )?;
            if open.replay {
                if kind == "replay_complete" {
                    open.replay = false;
                }
                // A replay never creates a live permission or a completion.
                return Ok(());
            }
            if kind == "state_update" {
                open.session = Some(session.to_owned());
                open.snapshot = true;
            }
        } else if bound != Some(session) {
            return Ok(());
        }
        if self.closed {
            return Err(invalid());
        }
        #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
        if let Some(output) = &mut self.output {
            let running = self
                .turn
                .as_ref()
                .is_some_and(|t| t.started && t.ended.is_none())
                && self.foreground == Foreground::Running
                && self.background.quiet();
            if self.opening.is_none() && bound == Some(session) {
                output.observe(update, running);
            }
        }
        match kind {
            "user_message" | "user_message_chunk" => {
                if let Some(turn) = &mut self.turn {
                    let id = nonempty(&update["messageId"]).ok_or_else(invalid)?;
                    if [&turn.inserted, &turn.observed]
                        .iter()
                        .any(|v| v.as_deref().is_some_and(|prior| prior != id))
                    {
                        return Err(invalid());
                    }
                    turn.observed = Some(id.into());
                }
            }
            "state_update" => {
                let state = match update["state"].as_str() {
                    Some("idle") => Foreground::Idle,
                    Some("running") => Foreground::Running,
                    Some("requires_action") => Foreground::Waiting,
                    _ => Foreground::Unknown,
                };
                let was_pending = !self.background.quiet();
                self.background.replace(update, session)?;
                #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
                if !self.background.quiet()
                    || !matches!(state, Foreground::Running | Foreground::Idle)
                    || (self.opening.is_none() && self.turn.is_none() && state != Foreground::Idle)
                {
                    self.clear_text();
                }
                let changed = self.foreground != state;
                self.foreground = state;
                if let Some(turn) = &mut self.turn {
                    #[cfg(target_os = "linux")]
                    turn.interrupt.transition()?;
                    if changed && turn.ended.is_some() {
                        // A background item can itself cause more foreground
                        // work before its original idle has been released.
                        if !was_pending
                            || !matches!(state, Foreground::Running | Foreground::Waiting)
                        {
                            return Err(invalid());
                        }
                        turn.ended = None;
                        turn.running_sent = false;
                    }
                    match state {
                        Foreground::Running | Foreground::Waiting => turn.started = true,
                        Foreground::Idle if changed && turn.started => {
                            let reason = nonempty(&update["stopReason"])
                                .unwrap_or("error:missing_stop_reason");
                            turn.ended = Some(reason.to_owned());
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn accept(&mut self, result: &Value) -> Result<String, OrchestrationError> {
        let id = nonempty(&result["messageId"]).ok_or_else(invalid)?;
        let turn = self.turn.as_mut().ok_or_else(invalid)?;
        if self.failed
            || turn.inserted.is_some()
            || turn.observed.as_deref().is_some_and(|v| v != id)
        {
            return Err(invalid());
        }
        turn.inserted = Some(id.into());
        Ok(id.into())
    }

    fn reviewing(&self) -> bool {
        !self.failed
            && !self.closed
            && self.opening.is_none()
            && self.closing.is_none()
            && self.foreground == Foreground::Idle
            && !self.background.quiet()
            && self.turn.as_ref().is_some_and(|t| {
                t.started && t.ended.is_some() && t.inserted.is_some() && t.inserted == t.observed
            })
    }

    pub(super) fn inspect(
        &mut self,
        binding: String,
        now: i64,
    ) -> Result<Value, OrchestrationError> {
        if !self.reviewing() {
            return Err(invalid());
        }
        self.entities.inspect(binding, now)
    }

    pub(super) fn select(
        &mut self,
        token: &str,
        ordinal: usize,
        binding: &str,
        now: i64,
    ) -> Result<Selection, OrchestrationError> {
        if !self.reviewing() {
            return Err(invalid());
        }
        self.entities.select(token, ordinal, binding, now)
    }

    pub(super) fn current(&self, selection: &Selection, now: i64) -> bool {
        self.reviewing() && self.entities.current(selection, now)
    }

    pub(super) fn closing(&self, id: u64) -> bool {
        self.closing == Some(id)
    }

    pub(super) fn disconnect(&mut self) {
        #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
        self.clear_text();
        self.failed = true;
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
    pub(super) fn awaiting_snapshot(&self) -> bool {
        !self.failed
            && !self.closed
            && self.opening.is_none()
            && self.closing.is_none()
            && self.foreground == Foreground::Idle
            && self.background.quiet()
            && self.turn.as_ref().is_some_and(|turn| {
                !turn.started
                    && !turn.running_sent
                    && turn.ended.is_none()
                    && turn.inserted.is_none()
                    && turn.observed.is_none()
            })
    }

    pub(super) fn can_request(&self) -> bool {
        !self.failed
            && self.closing.is_none()
            && !self.closed
            && self.turn.as_ref().is_some_and(|t| {
                #[cfg(target_os = "linux")]
                if t.interrupt.attempted() {
                    return false;
                }
                t.ended.is_none()
            })
    }

    fn drain(&mut self) -> Vec<AdapterEvent> {
        let mut events = Vec::new();
        if self.failed || self.closing.is_some() || self.closed {
            return events;
        }
        if let Some(turn) = &mut self.turn {
            if turn.inserted.is_none() || turn.observed != turn.inserted {
                return events;
            }
            if turn.started {
                self.background.progress(self.foreground, &mut events);
            }
            if turn.started && !turn.running_sent && self.foreground == Foreground::Running {
                turn.running_sent = true;
                events.push(AdapterEvent::ForegroundRunning);
            }
            if !self.background.quiet() {
                return events;
            }
            if let Some(stop_reason) = turn.ended.take() {
                #[cfg(target_os = "linux")]
                self.history
                    .complete(turn.inserted.as_deref(), turn.interrupt.attempted());
                #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
                if let Some(output) = &mut self.output {
                    if let Some(message) = turn.inserted.as_deref() {
                        output.complete(message, &stop_reason);
                    } else {
                        output.hide();
                    }
                }
                events.push(AdapterEvent::ForegroundEnded { stop_reason });
                self.turn = None;
            }
        }
        events
    }
}

impl SharedAcp {
    pub(super) fn v2_events(
        &mut self,
        tx: &broadcast::Sender<AdapterEventEnvelope>,
        epoch: u64,
        generation: u64,
        accepted: bool,
    ) {
        let Some(id) = self.active_prompt else {
            return;
        };
        let turn = format!("acp-{id}");
        let mut events = Vec::new();
        if accepted {
            events.push(AdapterEvent::PromptAccepted {
                turn_id: turn.clone(),
            });
        }
        events.extend(self.v2.drain());
        for event in events {
            if matches!(event, AdapterEvent::ForegroundEnded { .. }) {
                self.active_prompt = None;
                self.pending_permissions.clear();
            }
            let _ = tx.send(AdapterEventEnvelope {
                attempt_epoch: epoch,
                context_generation: generation,
                session_ref: self.session_id.clone().unwrap_or_default(),
                turn_ref: Some(turn.clone()),
                source_seq: self.next_seq(),
                event,
            });
        }
    }
}

#[cfg(test)]
#[path = "acp_v2_tests.rs"]
mod tests;
