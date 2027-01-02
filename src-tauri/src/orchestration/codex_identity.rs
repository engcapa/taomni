//! The reader owns turn admission. A provider can send an approval or finish
//! before the awaiting task gets scheduled. Validate once, then publish under
//! the same lock that guards the original request and current turn.
use super::*;

fn name(id: &str) -> bool {
    !id.is_empty() && id.trim() == id && !id.chars().any(char::is_control)
}

fn aliases(params: &Value, keys: &[&str], expected: &str) -> bool {
    keys.iter().all(|pointer| {
        params
            .pointer(pointer)
            .is_none_or(|id| id.as_str() == Some(expected))
    })
}

fn thread_matches(params: &Value, expected: &str) -> bool {
    aliases(params, &["/thread/id", "/threadId", "/thread_id"], expected)
}

fn turn_matches(params: &Value, expected: &str) -> bool {
    aliases(params, &["/turn/id", "/turnId", "/turn_id"], expected)
}

pub(super) fn opened_thread(value: &Value) -> Option<&str> {
    let id = value.pointer("/thread/id")?.as_str()?;
    (name(id) && thread_matches(value, id)).then_some(id)
}

pub(super) fn turn(value: &Value) -> Option<&str> {
    let id = value
        .pointer("/turn/id")
        .or_else(|| value.get("turnId"))?
        .as_str()?;
    (name(id) && turn_matches(value, id)).then_some(id)
}

// All three server paths require threadId. Only serverRequest/resolved can
// omit a turn entirely. Its typed request ID is still checked by resident.
pub(super) fn matches(params: &Value, thread: &str, active: &str) -> bool {
    params.get("threadId").and_then(Value::as_str) == Some(thread)
        && thread_matches(params, thread)
        && turn_matches(params, active)
}

pub(super) struct Pending {
    method: String,
    thread: Option<String>,
    reply: oneshot::Sender<Result<Value, String>>,
}

// Close every outstanding request before a late stdout frame can bind the
// actor again. This is transport retirement, not proof of OS process exit.
pub(super) fn withdraw(st: &mut SharedCodex, reason: &str) -> bool {
    for (_, pending) in st.pending_rpc.drain() {
        let _ = pending.reply.send(Err(reason.to_owned()));
    }
    st.pending_permissions.clear();
    st.active_turn_id.take().is_some()
}

fn opens(method: &str) -> bool {
    matches!(method, "thread/start" | "thread/resume" | "turn/start")
}

pub(super) fn reserve(
    state: &mut SharedCodex,
    id: u64,
    method: &str,
    params: &Value,
    reply: oneshot::Sender<Result<Value, String>>,
) -> bool {
    let thread = params.get("threadId").and_then(Value::as_str);
    if state.pending_rpc.contains_key(&id)
        || opens(method)
            && (state.active_turn_id.is_some()
                || state.pending_rpc.values().any(|call| opens(&call.method))
                || (method == "turn/start"
                    && (thread.is_none() || thread != state.thread_id.as_deref())))
    {
        return false;
    }
    state.pending_rpc.insert(
        id,
        Pending {
            method: method.to_owned(),
            thread: thread.map(str::to_owned),
            reply,
        },
    );
    true
}

// Also runs if launch admission is refused or the original waiter is dropped.
// The lock here ensures a woken caller observes all reader-side changes.
pub(super) struct Waiter<'a>(pub(super) &'a StdMutex<SharedCodex>, pub(super) u64);
impl Drop for Waiter<'_> {
    fn drop(&mut self) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending_rpc
            .remove(&self.1);
    }
}

enum Admission {
    Thread(String),
    Turn(String),
    Other,
}

fn admit(st: &SharedCodex, pending: &Pending, value: &Value) -> Option<Admission> {
    if !opens(&pending.method) {
        return Some(Admission::Other);
    }
    if st.active_turn_id.is_some() || st.liveness != LivenessState::Live {
        return None;
    }
    if pending.method == "turn/start" {
        let thread = st.thread_id.as_deref()?;
        if Some(thread) != pending.thread.as_deref() || !thread_matches(value, thread) {
            return None;
        }
        return Some(Admission::Turn(turn(value)?.to_owned()));
    }
    let thread = opened_thread(value)?;
    if (pending.method == "thread/resume" && pending.thread.as_deref() != Some(thread))
        || st.thread_id.as_deref().is_some_and(|prior| prior != thread)
    {
        return None;
    }
    Some(Admission::Thread(thread.to_owned()))
}

pub(super) fn complete(
    st: &mut SharedCodex,
    id: u64,
    result: Option<Value>,
    error: Option<Value>,
    events: &broadcast::Sender<AdapterEventEnvelope>,
    epoch: u64,
    generation: u64,
) {
    let Some(pending) = st.pending_rpc.remove(&id) else {
        return;
    };
    if let Some(err) = error {
        let _ = pending.reply.send(Err(err.to_string()));
        return;
    }
    let result = result.unwrap_or(Value::Null);
    let Some(admission) = admit(st, &pending, &result) else {
        // Keep the existing missing-context / unconfirmed-turn path and
        // never forward the unverified provider identity to the caller.
        let _ = pending.reply.send(Ok(Value::Null));
        return;
    };
    if pending.reply.send(Ok(result)).is_err() {
        return;
    }
    match admission {
        Admission::Thread(thread) => st.thread_id = Some(thread),
        Admission::Turn(turn_id) => {
            st.active_turn_id = Some(turn_id.clone());
            emit_locked(
                st,
                events,
                epoch,
                generation,
                AdapterEvent::PromptAccepted { turn_id },
            );
        }
        Admission::Other => {}
    }
}
