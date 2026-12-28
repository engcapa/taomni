//! Stable ACP v2, protocol revision 4d273392. A prompt reply acknowledges
//! insertion. Only a matching live foreground transition can end a turn.
use super::*;

#[derive(Default)]
pub(super) struct State {
    pub(super) stdio: bool,
    opening: Option<Opening>,
    foreground: Foreground,
    turn: Option<Turn>,
    failed: bool,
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
        || res.get("capabilities").is_some_and(|v| !v.is_object())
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
        if self.failed || self.opening.is_some() {
            return Err(invalid());
        }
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
            "session/prompt" => {
                if bound.is_none()
                    || bound != nonempty(&params["sessionId"])
                    || self.foreground != Foreground::Idle
                    || self.turn.is_some()
                {
                    return Err(invalid());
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
        if let Some(open) = &mut self.opening {
            if open.session.as_deref().is_some_and(|sid| sid != session) {
                return Ok(());
            }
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
                let changed = self.foreground != state;
                self.foreground = state;
                if let Some(turn) = &mut self.turn {
                    if changed && turn.ended.is_some() {
                        return Err(invalid());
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

    pub(super) fn disconnect(&mut self) {
        self.failed = true;
    }

    pub(super) fn can_request(&self) -> bool {
        !self.failed && self.turn.as_ref().is_some_and(|t| t.ended.is_none())
    }

    fn drain(&mut self) -> Vec<AdapterEvent> {
        let mut events = Vec::new();
        if self.failed {
            return events;
        }
        if let Some(turn) = &mut self.turn {
            if turn.inserted.is_none() || turn.observed != turn.inserted {
                return events;
            }
            if turn.started && !turn.running_sent && self.foreground == Foreground::Running {
                turn.running_sent = true;
                events.push(AdapterEvent::ForegroundRunning);
            }
            if let Some(stop_reason) = turn.ended.take() {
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
mod tests {
    use super::*;

    fn update(kind: &str, state: &str) -> Value {
        json!({"sessionId":"s","update":{"sessionUpdate":kind,"state":state,
            "messageId":"m","stopReason":"end_turn"}})
    }

    fn resume() -> State {
        let mut state = State::default();
        state
            .begin(1, "session/resume", &json!({"sessionId":"s"}), None)
            .unwrap();
        state
    }

    fn prompt(state: &mut State) -> Result<(), OrchestrationError> {
        state.begin(2, "session/prompt", &json!({"sessionId":"s"}), Some("s"))
    }

    #[test]
    fn r60_resume_requires_ordered_replay_and_matching_current_state_before_reply() {
        let idle = update("state_update", "idle");
        let replay = update("replay_complete", "");
        let mut wrong = idle.clone();
        wrong["sessionId"] = json!("other");
        for events in [
            vec![],
            vec![&idle],
            vec![&idle, &replay],
            vec![&replay, &wrong],
        ] {
            let mut s = resume();
            for event in events {
                s.observe(event, None).unwrap();
            }
            assert!(s.complete_open(1, &json!({})).is_err());
            assert!(prompt(&mut s).is_err());
        }
        let mut s = resume();
        s.observe(&replay, None).unwrap();
        s.observe(&update("state_update", "running"), None).unwrap();
        assert_eq!(
            s.complete_open(1, &json!({})).unwrap().as_deref(),
            Some("s")
        );
        assert!(prompt(&mut s).is_err());
        s.observe(&idle, Some("s")).unwrap();
        assert!(s.drain().is_empty());
        prompt(&mut s).unwrap();
        let mut fresh = State::default();
        fresh.begin(1, "session/new", &json!({}), None).unwrap();
        fresh.observe(&idle, None).unwrap();
        assert!(fresh.complete_open(1, &json!({})).is_err());
    }

    #[test]
    fn r60_insertion_and_live_idle_are_independent_and_duplicates_do_not_complete_twice() {
        for early in [false, true] {
            let mut s = State::default();
            prompt(&mut s).unwrap();
            let ack = json!({"messageId":"m"});
            if !early {
                s.accept(&ack).unwrap();
            }
            assert!(s.drain().is_empty());
            for event in [
                update("user_message", ""),
                update("state_update", "idle"),
                update("state_update", "requires_action"),
                update("state_update", "running"),
                update("state_update", "idle"),
                update("state_update", "idle"),
            ] {
                s.observe(&event, Some("s")).unwrap();
            }
            if early {
                assert!(s.drain().is_empty());
                s.accept(&ack).unwrap();
            }
            assert!(
                matches!(s.drain().as_slice(),[AdapterEvent::ForegroundEnded{stop_reason}] if stop_reason=="end_turn")
            );
            assert!(s.drain().is_empty());
            prompt(&mut s).unwrap();
            s.observe(&update("user_message", ""), Some("s")).unwrap();
            assert!(s.accept(&json!({"messageId":"other"})).is_err());
            assert!(s.accept(&json!({"stopReason":"end_turn"})).is_err());
            s.disconnect();
            assert!(s.accept(&ack).is_err());
            assert!(prompt(&mut s).is_err());
        }
    }

    #[test]
    fn r60_v2_requires_info_and_typed_permission_subject() {
        assert!(initialize(&json!({"agentInfo":{"name":"x","version":"1"}})).is_err());
        assert!(initialize(&json!({"info":{"name":"x","version":"2"},"capabilities":{"session":{"mcp":{"stdio":{}}}}})).unwrap());
        assert_eq!(
            permission(&json!({"title":"allow","toolCall":{"toolCallId":"id"}})),
            None
        );
        assert_eq!(
            permission(&json!({"title":"allow","subject":{"type":"command","toolCallId":"id"}})),
            None
        );
        assert_eq!(
            permission(
                &json!({"title":"allow","subject":{"type":"tool_call","toolCall":{"toolCallId":"id"}}})
            ),
            Some(("allow", "id"))
        );
    }
}
