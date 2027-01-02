//! A pump belongs to one physical actor incarnation. A resident actor may
//! span multiple dispatch epochs; a replacement must never inherit its cursor.
use super::adapters::{AdapterEvent, AdapterEventEnvelope};
use std::collections::HashSet;

pub(super) struct ActorEventCursor {
    launch_epoch: u64,
    generation: u64,
    last_seq: u64,
    session: Option<String>,
    turn: Option<String>,
    ended_turns: HashSet<String>,
}

impl ActorEventCursor {
    pub(super) fn new(launch_epoch: u64, generation: u64, session: Option<String>) -> Self {
        Self {
            launch_epoch,
            generation,
            last_seq: 0,
            session,
            turn: None,
            ended_turns: HashSet::new(),
        }
    }

    /// A replacement may inherit a completed conversation, never just the
    /// ID supplied when the physical actor was first constructed.
    pub(super) fn idle_session(&self) -> Option<&str> {
        if self.turn.is_some() || self.ended_turns.is_empty() {
            return None;
        }
        self.session.as_deref()
    }

    // A resident process keeps its original cursor across a lease rotation.
    // Bind a control to the live turn, not just the latest dispatch epoch.
    #[cfg(target_os = "linux")]
    pub(super) fn controls(&self, launch: u64, generation: u64, session: &str, turn: &str) -> bool {
        self.launch_epoch == launch
            && self.generation == generation
            && self.session.as_deref() == Some(session)
            && self.turn.as_deref() == Some(turn)
            && !self.ended_turns.contains(turn)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn reconnecting(&self, env: &AdapterEventEnvelope) -> bool {
        self.last_seq.checked_add(1) == Some(env.source_seq)
            && env.turn_ref.as_ref().is_some_and(|turn| {
                self.controls(
                    env.attempt_epoch,
                    env.context_generation,
                    &env.session_ref,
                    turn,
                )
            })
            && matches!(&env.event, AdapterEvent::Disconnected{reason} if reason=="acp_transport_closed")
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
    pub(super) fn ended(&self, epoch: u64, session: &str, turn: &str) -> bool {
        self.launch_epoch == epoch
            && self.generation == epoch
            && self.session.as_deref() == Some(session)
            && self.turn.is_none()
            && self.ended_turns.len() == 1
            && self.ended_turns.contains(turn)
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
    pub(super) fn ended_conversation(
        &self,
        session: &str,
        previous: impl Iterator<Item = String>,
        turn: &str,
    ) -> bool {
        let mut expected = HashSet::new();
        for earlier in previous {
            if !expected.insert(earlier) {
                return false;
            }
        }
        self.launch_epoch == 1
            && self.generation == 1
            && self.turn.is_none()
            && self.session.as_deref() == Some(session)
            && expected.insert(turn.to_owned())
            && self.ended_turns == expected
    }

    pub(super) fn accepts(&mut self, env: &AdapterEventEnvelope) -> bool {
        if env.attempt_epoch != self.launch_epoch
            || env.context_generation != self.generation
            || env.source_seq <= self.last_seq
        {
            return false;
        }
        let transport_end = matches!(
            env.event,
            AdapterEvent::Disconnected { .. } | AdapterEvent::ProcessExited { .. }
        );
        if !transport_end {
            if env.session_ref.is_empty() {
                if matches!(env.event, AdapterEvent::Initialized { .. }) {
                    self.last_seq = env.source_seq;
                    return true;
                }
                return false;
            }
            match &self.session {
                Some(session) if session != &env.session_ref => return false,
                None => {}
                _ => {}
            }
            if let AdapterEvent::PromptAccepted { turn_id } = &env.event {
                if turn_id.is_empty()
                    || env.turn_ref.as_ref() != Some(turn_id)
                    || self.ended_turns.contains(turn_id)
                    || self.turn.as_ref().is_some_and(|turn| turn != turn_id)
                {
                    return false;
                }
                self.turn = Some(turn_id.clone());
            } else if let Some(turn) = env.turn_ref.as_ref() {
                if turn.is_empty()
                    || self.ended_turns.contains(turn)
                    || self.turn.as_ref().is_some_and(|current| current != turn)
                {
                    return false;
                }
                self.turn = Some(turn.clone());
            }
            // Only initialization and transport lifecycle events may omit a
            // turn. In particular, a permission or usage event without a
            // matching turn must not change the current approval/bill.
            if env.turn_ref.is_none() && !matches!(env.event, AdapterEvent::Initialized { .. }) {
                return false;
            }
            if matches!(env.event, AdapterEvent::ForegroundEnded { .. }) {
                let Some(ended) = self.turn.take() else {
                    return false;
                };
                self.ended_turns.insert(ended);
            }
            if self.session.is_none() {
                self.session = Some(env.session_ref.clone());
            }
        }
        self.last_seq = env.source_seq;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r2793_idle_identity_follows_completed_turns_and_resets_for_a_replacement() {
        for (epoch, known) in [(1, None), (4, Some("thread".to_owned()))] {
            let mut cursor = ActorEventCursor::new(epoch, epoch, known);
            assert_eq!(cursor.idle_session(), None);
            for (seq, turn) in [(1, "turn-1"), (3, "turn-2")] {
                let mut env = AdapterEventEnvelope {
                    attempt_epoch: epoch,
                    context_generation: epoch,
                    session_ref: "thread".into(),
                    source_seq: seq,
                    turn_ref: Some(turn.into()),
                    event: AdapterEvent::PromptAccepted {
                        turn_id: turn.into(),
                    },
                };
                assert!(cursor.accepts(&env));
                assert_eq!(cursor.idle_session(), None);
                env.source_seq += 1;
                env.event = AdapterEvent::ForegroundEnded {
                    stop_reason: "completed".into(),
                };
                assert!(cursor.accepts(&env));
                assert_eq!(cursor.idle_session(), Some("thread"));
            }
        }
    }

    #[test]
    fn drops_replaced_actors_duplicate_sequences_wrong_sessions_and_ended_turns() {
        let mut cursor = ActorEventCursor::new(3, 2, Some("s".into()));
        let mut env = AdapterEventEnvelope {
            attempt_epoch: 3,
            context_generation: 2,
            session_ref: "s".into(),
            source_seq: 1,
            turn_ref: Some("t1".into()),
            event: AdapterEvent::PromptAccepted {
                turn_id: "t1".into(),
            },
        };
        assert!(cursor.accepts(&env));
        assert!(!cursor.accepts(&env));
        env.source_seq += 1;
        env.event = AdapterEvent::ForegroundEnded {
            stop_reason: "completed".into(),
        };
        assert!(cursor.accepts(&env));
        env.source_seq += 1;
        assert!(!cursor.accepts(&env));
        env.turn_ref = Some("t2".into());
        env.event = AdapterEvent::PromptAccepted {
            turn_id: "t2".into(),
        };
        env.context_generation = 1;
        assert!(!cursor.accepts(&env));
        env.context_generation = 2;
        env.session_ref = "other".into();
        assert!(!cursor.accepts(&env));
        env.session_ref = "s".into();
        assert!(cursor.accepts(&env));
        env.source_seq += 1;
        env.event = AdapterEvent::ForegroundEnded {
            stop_reason: "completed".into(),
        };
        assert!(cursor.accepts(&env));
        env.source_seq += 1;
        env.turn_ref = Some("t1".into());
        assert!(!cursor.accepts(&env), "older completed turn was reused");
        env.turn_ref = None;
        env.event = AdapterEvent::RequiresAction {
            request_id: serde_json::json!("late"),
            tool_name: "Read".into(),
            offered_options: vec!["allow_once".into()],
        };
        assert!(!cursor.accepts(&env));
        env.turn_ref = Some("t3".into());
        env.event = AdapterEvent::PromptAccepted {
            turn_id: "other".into(),
        };
        assert!(!cursor.accepts(&env));
        env.event = AdapterEvent::PromptAccepted {
            turn_id: "t3".into(),
        };
        assert!(cursor.accepts(&env));
    }
}

#[test]
#[cfg(target_os = "linux")]
fn r122_resident_controls_bind_to_the_active_physical_turn() {
    let mut cursor = ActorEventCursor::new(4, 7, Some("s".into()));
    let mut env = AdapterEventEnvelope {
        attempt_epoch: 4,
        context_generation: 7,
        session_ref: "s".into(),
        turn_ref: Some("acp-2".into()),
        source_seq: 1,
        event: AdapterEvent::PromptAccepted {
            turn_id: "acp-2".into(),
        },
    };
    assert!(!cursor.controls(4, 7, "s", "acp-2"));
    assert!(cursor.accepts(&env));
    assert!(cursor.controls(4, 7, "s", "acp-2"));
    assert!(!cursor.controls(5, 7, "s", "acp-2"));
    assert!(!cursor.controls(4, 8, "s", "acp-2"));
    assert!(!cursor.controls(4, 7, "other", "acp-2"));
    assert!(!cursor.controls(4, 7, "s", "acp-4"));
    env.source_seq += 1;
    env.event = AdapterEvent::ForegroundEnded {
        stop_reason: "end_turn".into(),
    };
    assert!(cursor.accepts(&env));
    assert!(!cursor.controls(4, 7, "s", "acp-2"));
    env.turn_ref = Some("acp-4".into());
    env.source_seq += 1;
    env.event = AdapterEvent::PromptAccepted {
        turn_id: "acp-4".into(),
    };
    assert!(cursor.accepts(&env));
    assert!(cursor.controls(4, 7, "s", "acp-4"));
}
