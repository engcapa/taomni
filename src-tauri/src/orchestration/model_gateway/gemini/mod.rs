//! Dedicated, user-selected Gemini Developer API path. A conventional
//! Gemini ACP session and every other ACP peer keep their existing identity.
use super::{
    Bound, Manifest, Result, billing_admission,
    contract::{Projection, digest, safe_fields},
    denied,
    measurement::{Counts, Reading},
};
use crate::orchestration::{
    executor::EphemeralSecretFilter, search_projection::restricted, store::OrchestrationStore,
    supervisor::SupervisorConfig, supervisor_actors::managed_cli,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;
use zeroize::Zeroizing;

mod output;
#[cfg(test)]
pub(super) use super::owner_events::EventStream;
pub(super) use output::{Frames, response};

pub(in crate::orchestration) fn launch(
    agent: &str,
    id: &str,
    config: &SupervisorConfig,
    read_only: bool,
    incompatible: bool,
    env: &[(String, String)],
) -> Result<Option<String>> {
    if !matches!(agent, "ACP · Gemini" | "DeepSeek API")
        || !super::reserved_slot(billing_admission::launch_slot(id)?.as_deref())
    {
        return Ok(None);
    }
    let cli = managed_cli(config)
        .and_then(|p| p.to_str().map(str::to_owned))
        .ok_or_else(denied)?;
    if !billing_admission::attested_launch(id)
        || !read_only
        || incompatible
        || ![
            ("TAOMNI_MANAGED_PROVIDER", "1"),
            ("TAOMNI_CLI_BIN", cli.as_str()),
            ("TAOMNI_AGENT_ID", agent),
            ("TAOMNI_DISPATCH_ID", id),
        ]
        .iter()
        .all(|(k, v)| {
            let mut keys = env.iter().filter(|(name, _)| name == k);
            keys.next().is_some_and(|(_, value)| value == v) && keys.next().is_none()
        })
    {
        return Err(denied());
    }
    Ok(Some(cli))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Prompt {
    text: String,
    model: String,
    max_output_tokens: u64,
    session_id: String,
}

pub(super) fn plain(s: &str, limit: usize) -> bool {
    !s.trim().is_empty()
        && s.len() <= limit
        && !restricted(s, &EphemeralSecretFilter::new(0, vec![]))
        && !s.chars().any(
            |c| matches!(c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2060}'..='\u{206f}'|'\u{feff}'),
        )
        && !s.contains("AIza")
}

pub(super) fn canonical(manifest: &Manifest, text: &str) -> Result<String> {
    if manifest.deepseek() {
        return super::deepseek::canonical(manifest, text);
    }
    if !manifest.gemini() || !plain(text, 16 * 1024) {
        return Err(denied());
    }
    let body = json!({
        "contents":[{"role":"user","parts":[{"text":text}]}],
        "generationConfig":{
            "candidateCount":1,"maxOutputTokens":manifest.max_output_tokens,
            "responseMimeType":"text/plain"
        }
    });
    if !safe_fields(&body) {
        return Err(denied());
    }
    Ok(body.to_string())
}

pub(super) fn project(manifest: &Manifest, bytes: &[u8]) -> Result<Projection> {
    let req: Prompt = serde_json::from_slice(bytes).map_err(|_| denied())?;
    if req.model != manifest.model
        || req.max_output_tokens != manifest.max_output_tokens
        || !Uuid::parse_str(&req.session_id)
            .is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == req.session_id)
    {
        return Err(denied());
    }
    Ok(Projection {
        body: canonical(manifest, &req.text)?,
        stream: manifest.owner_stream(),
        beta: None,
        local_session: Some(req.session_id),
    })
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Input {
    pub(super) digest: String,
    pub(super) session: String,
    pub(super) revision: i64,
    pub(super) context: Option<super::review::dialog::Binding>,
}

pub(super) fn in_foreground(s: &OrchestrationStore, bound: &Bound) -> Result<bool> {
    s.conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM dispatches d JOIN sessions ss ON ss.id='sess-'||d.id
          AND ss.dispatch_id=d.id AND ss.context_generation=d.epoch
          WHERE d.id=?1 AND d.slot_held=1 AND ss.foreground_state='running')",
            [&bound.dispatch],
            |r| r.get(0),
        )
        .map_err(|_| denied())
}

// Detect a changed owner, body, scope or revision at every dispatch check.
// Only the user's own objective is eligible, never a generated launch brief.
pub(super) fn objective(bound: &Bound, s: &OrchestrationStore, epoch: i64) -> Result<Input> {
    if epoch != 1 || !bound.manifest.owner_turn() {
        return Err(denied());
    }
    let (text,session,revision):(String,String,i64)=s.conn.query_row(
        "SELECT r.objective,ss.native_session_ref,t.revision FROM tasks t JOIN runs r ON r.id=t.run_id JOIN dispatches d ON d.id=t.active_dispatch_id
         JOIN sessions ss ON ss.dispatch_id=d.id AND ss.id='sess-'||d.id AND ss.context_generation=d.epoch
         JOIN dispatch_billing_pins p ON p.dispatch_id=d.id AND p.epoch=d.epoch AND p.profile_generation=?4
         JOIN billing_identities b ON b.dispatch_id=d.id AND b.native_session_ref=ss.native_session_ref
           AND b.profile_generation=?4 AND b.identity_json=p.identity_json
         WHERE t.id=?1 AND r.id=?2 AND d.id=?3 AND d.task_id=t.id AND d.epoch=1 AND d.state='active'
           AND d.submission='accepted' AND ss.provider=?5 AND ss.submission='accepted'
           AND ss.liveness='live' AND ss.foreground_state IN ('running','idle')
           AND json_extract(p.identity_json,'$.provider')=ss.provider
           AND NOT EXISTS (SELECT 1 FROM sessions x WHERE x.dispatch_id=d.id AND x.id!=ss.id)
           AND d.environment_id='local' AND d.agent_id=t.agent_id AND t.agent_id=?6
           AND r.lead_agent=t.agent_id AND t.role='worker' AND t.parent_task_id IS NULL AND t.state='running'
           AND t.attempt_count=1 AND r.state='active' AND d.fenced_at IS NULL
           AND json_array_length(t.requested_scope_json)=2
           AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
           AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='model.request')
           AND json_extract(t.spec_json,'$.objective')=r.objective
           AND json_extract(t.spec_json,'$.phase')='analyze'
           AND NOT EXISTS(SELECT 1 FROM tasks x WHERE x.run_id=t.run_id AND x.id!=t.id)",
        params![bound.task,bound.run,bound.dispatch,s.generation(),bound.manifest.provider(),bound.manifest.agent()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))
    ).map_err(|_|denied())?;
    Ok(Input {
        digest: digest(canonical(&bound.manifest, &text)?.as_bytes()),
        session,
        revision,
        context: super::review::dialog::binding(s, bound)?,
    })
}

pub(super) fn matches_request(manifest: &Manifest, req: &Projection, pin: Option<&Input>) -> bool {
    match (manifest.owner_turn(), pin, &req.local_session) {
        (true, Some(expected), Some(session)) => {
            req.stream == manifest.owner_stream()
                && req.beta.is_none()
                && digest(req.body.as_bytes()) == expected.digest
                && session == &expected.session
        }
        (false, None, None) => true,
        _ => false,
    }
}
