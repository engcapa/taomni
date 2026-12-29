//! An interruption is scoped to one matching, accepted live root message.
//! A delivered notification never doubles as an idle or exit receipt.
use super::{Foreground, OrchestrationError, State, Value, invalid, json};

type Result<T> = std::result::Result<T, OrchestrationError>;

#[derive(Default)]
pub(super) struct Interrupt {
    review: Option<Review>,
    attempted: bool,
    revision: u64,
}

struct Review {
    token: String,
    authority: String,
    expires: i64,
}

pub(in crate::orchestration::acp_actor) struct Interruption {
    message: String,
    expires: i64,
    revision: u64,
}

impl Interrupt {
    pub(super) fn transition(&mut self) -> Result<()> {
        self.review = None;
        self.revision = self.revision.checked_add(1).ok_or_else(invalid)?;
        Ok(())
    }

    pub(super) fn attempted(&self) -> bool {
        self.attempted
    }
}

impl State {
    pub(super) fn running_turn(&self) -> Result<&super::Turn> {
        let turn = self.turn.as_ref().ok_or_else(invalid)?;
        if self.failed
            || self.closed
            || self.closing.is_some()
            || self.opening.is_some()
            || self.foreground != Foreground::Running
            || !self.background.quiet()
            || !turn.started
            || !turn.running_sent
            || turn.ended.is_some()
            || turn.inserted.is_none()
            || turn.inserted != turn.observed
        {
            return Err(invalid());
        }
        Ok(turn)
    }

    pub(in crate::orchestration::acp_actor) fn inspect_interrupt(
        &mut self,
        authority: String,
        now: i64,
    ) -> Result<Value> {
        if self.running_turn()?.interrupt.attempted() || authority.is_empty() {
            return Err(invalid());
        }
        let token = uuid::Uuid::new_v4().to_string();
        let expires = now.checked_add(60_000).ok_or_else(invalid)?;
        let result = json!({"status":"running","review":token,"expiresAtMs":expires});
        self.turn.as_mut().ok_or_else(invalid)?.interrupt.review = Some(Review {
            token,
            authority,
            expires,
        });
        Ok(result)
    }

    pub(in crate::orchestration::acp_actor) fn interrupt(
        &mut self,
        token: &str,
        authority: &str,
        now: i64,
    ) -> Result<Interruption> {
        let turn = self.running_turn()?;
        let view = turn.interrupt.review.as_ref().ok_or_else(invalid)?;
        if turn.interrupt.attempted()
            || view.expires <= now
            || view.token != token
            || view.authority != authority
        {
            return Err(invalid());
        }
        let permit = Interruption {
            message: turn.inserted.clone().ok_or_else(invalid)?,
            expires: view.expires,
            revision: turn.interrupt.revision,
        };
        let state = &mut self.turn.as_mut().ok_or_else(invalid)?.interrupt;
        state.attempted = true;
        state.review = None;
        Ok(permit)
    }

    pub(in crate::orchestration::acp_actor) fn may_interrupt(
        &self,
        permit: &Interruption,
        now: i64,
    ) -> bool {
        self.running_turn().is_ok_and(|turn| {
            turn.interrupt.attempted()
                && permit.expires > now
                && permit.revision == turn.interrupt.revision
                && turn.inserted.as_ref() == Some(&permit.message)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::adapters::AdapterEvent;

    fn notify(state: &mut State, update: Value) {
        state
            .observe(
                &json!({"sessionId":"private-root","update":update}),
                Some("private-root"),
            )
            .unwrap();
    }
    fn running(state: &mut State) {
        notify(
            state,
            json!({"sessionUpdate":"state_update","state":"running","background":[]}),
        );
    }
    fn start() -> State {
        let mut state = State::default();
        state
            .begin(
                3,
                "session/prompt",
                &json!({"sessionId":"private-root"}),
                Some("private-root"),
            )
            .unwrap();
        state
    }
    fn active() -> State {
        let mut state = start();
        running(&mut state);
        notify(
            &mut state,
            json!({"sessionUpdate":"user_message","messageId":"private-message"}),
        );
        state
            .accept(&json!({"messageId":"private-message"}))
            .unwrap();
        assert!(matches!(
            state.drain().as_slice(),
            [AdapterEvent::ForegroundRunning]
        ));
        state
    }
    #[test]
    fn r240_foreground_interruption_requires_an_inserted_echoed_and_running_root_with_a_quiet_snapshot()
     {
        let mut state = start();
        let inspect = |s: &mut State| s.inspect_interrupt("bind".into(), 1);
        assert!(inspect(&mut state).is_err());
        running(&mut state);
        assert!(inspect(&mut state).is_err());
        state
            .accept(&json!({"messageId":"private-message"}))
            .unwrap();
        assert!(inspect(&mut state).is_err());
        notify(
            &mut state,
            json!({"sessionUpdate":"user_message","messageId":"private-message"}),
        );
        assert!(inspect(&mut state).is_err());
        state.drain();
        let view = inspect(&mut state).unwrap();
        assert!(!view.to_string().contains("private-"));
        assert_eq!(view.as_object().unwrap().len(), 3);
        assert_eq!(view["expiresAtMs"], 60001);
        assert!(
            state
                .select(view["review"].as_str().unwrap(), 1, "bind", 2)
                .is_err()
        );
        for update in [
            json!({"state":"requires_action","background":[]}),
            json!({"state":"running"}),
            json!({"state":"running","background":[{"type":"terminal","terminalId":"private-t"}]}),
            json!({"state":"idle","background":[],"stopReason":"end_turn"}),
            json!({"state":"other","background":[]}),
        ] {
            let mut state = active();
            let mut update = update;
            update["sessionUpdate"] = json!("state_update");
            notify(&mut state, update);
            assert!(inspect(&mut state).is_err());
        }
    }

    #[test]
    fn r240_interrupt_consent_is_single_use_and_must_still_match_at_writer_drain() {
        let mut state = active();
        let view = state.inspect_interrupt("a".into(), 1).unwrap();
        let key = view["review"].as_str().unwrap();
        assert!(state.interrupt(key, "changed", 2).is_err());
        assert!(state.interrupt(key, "a", 60001).is_err());
        let view = state.inspect_interrupt("a".into(), 3).unwrap();
        assert!(state.interrupt(key, "a", 4).is_err());
        running(&mut state);
        assert!(
            state
                .interrupt(view["review"].as_str().unwrap(), "a", 4)
                .is_err()
        );
        let view = state.inspect_interrupt("a".into(), 5).unwrap();
        let key = view["review"].as_str().unwrap();
        let permit = state.interrupt(key, "a", 6).unwrap();
        assert!(state.may_interrupt(&permit, 7));
        assert!(!state.may_interrupt(&permit, 60005));
        assert!(!state.can_request());
        assert!(state.interrupt(key, "a", 7).is_err());
        assert!(state.inspect_interrupt("a".into(), 7).is_err());
        assert!(state.drain().is_empty());
        running(&mut state);
        assert!(!state.may_interrupt(&permit, 8));
        assert!(state.inspect_interrupt("a".into(), 9).is_err());
    }

    #[test]
    fn r240_notification_never_proves_cancellation_or_releases_an_incomplete_background() {
        for reason in ["cancelled", "end_turn", "error"] {
            let mut state = active();
            let view = state.inspect_interrupt("a".into(), 2).unwrap();
            let permit = state
                .interrupt(view["review"].as_str().unwrap(), "a", 3)
                .unwrap();
            assert!(state.drain().is_empty());
            notify(
                &mut state,
                json!({"sessionUpdate":"state_update","state":"idle","stopReason":reason}),
            );
            assert!(!state.may_interrupt(&permit, 4));
            assert!(matches!(
                state.drain().as_slice(),
                [AdapterEvent::AcpBackground { activity: Some(_) }]
            ));
            notify(
                &mut state,
                json!({"sessionUpdate":"state_update","state":"idle","background":[]}),
            );
            assert!(
                matches!(state.drain().as_slice(),[AdapterEvent::AcpBackground{activity:None},
                AdapterEvent::ForegroundEnded{stop_reason}] if stop_reason==reason)
            );
            assert!(state.drain().is_empty());
            assert!(state.inspect_interrupt("a".into(), 5).is_err());
        }
        let mut state = active();
        let key = state.inspect_interrupt("a".into(), 2).unwrap();
        let permit = state
            .interrupt(key["review"].as_str().unwrap(), "a", 3)
            .unwrap();
        state.disconnect();
        assert!(!state.may_interrupt(&permit, 4));
        assert!(state.drain().is_empty());
    }
}
