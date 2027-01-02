//! Only a registered, settled attempt may be offered for human selection.
//! Neither this projection nor winner registration merges or removes checkouts.
use super::super::contract::{ErrorCode, OrchestrationError};
use super::super::scheduler::{store_err, store_msg_err};
use super::super::store::OrchestrationStore;
use super::{RaceContestant, RaceSelectionReceipt, load_race_contestants};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;

#[path = "race_artifact.rs"]
mod artifact;
pub(in crate::orchestration) use artifact::winner_tree;

type Result<T> = std::result::Result<T, OrchestrationError>;

fn corrupt() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.raceCorrupt")
}

fn incomplete() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        false,
        "orch.error.raceWinnerNotCompleted",
    )
}

fn settled() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.raceAlreadySettled")
}

struct Candidate {
    run: String,
    dispatch: String,
    contestants: Vec<RaceContestant>,
}

// race.create requests exactly these two actions. mint_dispatch_grant copies
// the scope at claim time. Both records must independently match the contract.
fn race_scope(raw: &str) -> bool {
    serde_json::from_str::<[String; 2]>(raw).is_ok_and(|[a, b]| {
        matches!(
            (a.as_str(), b.as_str()),
            ("worktree:read", "worktree:write") | ("worktree:write", "worktree:read")
        )
    })
}

fn roster_prefix<'a>(race: &'a str, members: &[RaceContestant]) -> Result<&'a str> {
    let prefix = race
        .strip_prefix("race-")
        .and_then(|id| id.get(..6))
        .ok_or_else(corrupt)?;
    if !(2..=3).contains(&members.len()) {
        return Err(corrupt());
    }
    for (index, member) in members.iter().enumerate() {
        if members[..index].iter().any(|prior| {
            prior.task_id == member.task_id
                || prior.branch == member.branch
                || prior.worktree_path == member.worktree_path
                || prior.budget_scope_key == member.budget_scope_key
        }) {
            return Err(corrupt());
        }
        let tree = format!("wt-race-{prefix}-{}", index + 1);
        if member
            .worktree_path
            .file_name()
            .and_then(|name| name.to_str())
            != Some(tree.as_str())
        {
            return Err(corrupt());
        }
    }
    Ok(prefix)
}

/// The task query already narrows a race to the same run and an open result.
/// A spec can name any race, so expose the id only after matching the entire
/// stored roster to these rows. Read each roster once, even with many claims.
pub(in crate::orchestration) fn retain_registered(store: &OrchestrationStore, rows: &mut [Value]) {
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, row) in rows.iter_mut().enumerate() {
        if let Value::String(race) = row["openRaceId"].take() {
            groups.entry(race).or_default().push(index);
        }
    }
    for (race, indices) in groups {
        let Ok(members) = load_race_contestants(store, &race) else {
            continue;
        };
        if roster_prefix(&race, &members).is_err() {
            continue;
        }
        let confirmed = members
            .iter()
            .map(|member| {
                indices.iter().copied().find(|&index| {
                    let row = &rows[index];
                    row["id"] == member.task_id
                        && row["agentId"] == member.provider_instance
                        && row["branch"] == member.branch
                        && row["parentTaskId"].is_null()
                        && row["planOnly"] == false
                })
            })
            .collect::<Option<Vec<_>>>();
        if let Some(confirmed) = confirmed {
            for index in confirmed {
                rows[index]["openRaceId"] = Value::String(race.clone());
            }
        }
    }
}

pub(super) fn registered(
    store: &OrchestrationStore,
    race: &str,
    run: &str,
    selected: Option<(&str, &str)>,
    members: &[RaceContestant],
) -> Result<()> {
    let (winner, dispatch) = selected.unzip();
    let prefix = roster_prefix(race, members)?;
    let mut origin = None;
    for (index, member) in members.iter().enumerate() {
        let tree = format!("wt-race-{prefix}-{}", index + 1);
        let path = member.worktree_path.to_str().ok_or_else(corrupt)?;
        if member.provider_default
            && !super::models::is_default(&member.model_id, &member.provider_instance)
        {
            return Err(corrupt());
        }
        // The scheduler can complete a claim without adopting the original
        // checkout. Once adopted, only the exact winning dispatch may own it.
        // Creation replay has no winner and must check every checkout.
        let (root,scope): ((String,String),String) = store.conn.query_row(
            "SELECT w.repo_root,w.base_commit,t.requested_scope_json FROM tasks t
             JOIN worktrees w ON w.task_id=t.id AND w.run_id=t.run_id AND w.branch=t.branch
             WHERE t.id=?1 AND t.run_id=?2 AND t.branch=?3 AND t.agent_id=?4
               AND t.role='worker' AND t.parent_task_id IS NULL
               AND json_extract(t.spec_json,'$.raceId')=?5
               AND json_extract(t.spec_json,'$.providerInstance')=?4
               AND ((NOT ?13 AND json_extract(t.spec_json,'$.modelId')=?6 AND json_type(t.spec_json,'$.raceDefault') IS NULL)
                    OR (?13 AND json_type(t.spec_json,'$.modelId') IS NULL AND json_extract(t.spec_json,'$.raceDefault')=?6))
               AND json_extract(t.spec_json,'$.budgetScopeKey')=?7
               AND json_extract(t.spec_json,'$.budgetLimitNano')=?8
               AND json_extract(t.spec_json,'$.planOnly')=0
               AND w.id=?9 AND w.worktree_path=?10 AND w.repo_root<>'' AND w.base_commit<>''
               AND ((?11 IS NOT NULL AND t.id<>?11) OR (w.quarantined=0 AND
                    (w.owner_dispatch_id IS NULL OR w.owner_dispatch_id=?12 OR
                     (?11 IS NULL AND EXISTS (SELECT 1 FROM dispatches d WHERE d.id=w.owner_dispatch_id AND d.task_id=t.id)))))
               AND NOT EXISTS (SELECT 1 FROM worktrees x WHERE x.id<>w.id AND x.worktree_path=w.worktree_path)",
             params![member.task_id,run,member.branch,member.provider_instance,race,
                 member.model_id,member.budget_scope_key,member.budget_limit_nano,tree,path,winner,dispatch,
                 member.provider_default],
             |r| Ok(((r.get(0)?,r.get(1)?),r.get(2)?)),
        ).optional().map_err(|e| store_err("verify race registration",e))?.ok_or_else(corrupt)?;
        if !race_scope(&scope) || origin.get_or_insert(root.clone()) != &root {
            return Err(corrupt());
        }
    }
    Ok(())
}

fn verify(
    store: &OrchestrationStore,
    race: &str,
    task: &str,
    selected_at: Option<i64>,
) -> Result<Candidate> {
    let contestants = load_race_contestants(store, race)?;
    if !contestants.iter().any(|c| c.task_id == task) {
        return Err(OrchestrationError::new(
            ErrorCode::NotFound,
            false,
            "orch.error.raceContestantNotFound",
        ));
    }
    let run: String = store
        .conn
        .query_row(
            "SELECT r.run_id FROM races r JOIN runs u ON u.id=r.run_id
         WHERE r.race_id=?1 AND u.state IN ('active','settled')
           AND ((?2 IS NULL AND r.winner_task_id IS NULL AND r.settled_at IS NULL)
             OR (r.winner_task_id=?3 AND r.settled_at=?2))",
            params![race, selected_at, task],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| store_err("check open race", e))?
        .ok_or_else(settled)?;
    // An expired grant does not invalidate completed work. Prove authority
    // at dispatch and settlement, without extending it or granting new use.
    let (dispatch,actions): (String,String) = store.conn.query_row(
        "SELECT d.id,g.actions_json FROM tasks t JOIN dispatches d ON d.task_id=t.id AND d.attempt_seq=t.attempt_count
          JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id AND g.run_id=t.run_id
          WHERE t.id=?1 AND t.run_id=?2 AND t.state='completed'
            AND t.attempt_count>0 AND t.active_dispatch_id IS NULL
            AND d.agent_id=t.agent_id AND d.state='settled' AND d.outcome='succeeded'
            AND d.slot_held=0 AND d.fenced_at IS NULL AND d.settled_at>=d.created_at
            AND (?3 IS NULL OR d.settled_at<=?3)
            AND typeof(d.created_at)='integer' AND typeof(d.settled_at)='integer'
            AND typeof(g.expires_at)='integer' AND typeof(g.created_at)='integer'
            AND g.created_at<=d.created_at AND g.expires_at>d.settled_at
            AND (g.revoked_at IS NULL OR (typeof(g.revoked_at)='integer' AND g.revoked_at>d.settled_at))
            AND NOT EXISTS (SELECT 1 FROM dispatches x WHERE x.task_id=t.id
                 AND (x.attempt_seq>d.attempt_seq OR x.slot_held<>0 OR x.state IN ('active','starting','stopping')))",
        params![task,run,selected_at], |r|Ok((r.get(0)?,r.get(1)?)),
    ).optional().map_err(|e|store_err("verify latest race winner",e))?.ok_or_else(incomplete)?;
    if !race_scope(&actions) {
        return Err(incomplete());
    }
    registered(store, race, &run, Some((task, &dispatch)), &contestants)?;
    let pending: bool = store.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM effects e LEFT JOIN dispatches d ON d.id=e.dispatch_id
          WHERE (e.task_id=?1 OR d.task_id=?1)
            AND (e.run_id<>?2 OR e.task_id<>?1 OR d.task_id IS NOT ?1 OR e.state NOT IN ('confirmed','failed')))",
        params![task,run], |r|r.get(0),
    ).map_err(|e|store_err("verify race effects",e))?;
    if pending {
        return Err(OrchestrationError::new(
            ErrorCode::EffectUnknown,
            false,
            "orch.error.effectUnknown",
        ));
    }
    Ok(Candidate {
        run,
        dispatch,
        contestants,
    })
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SelectionRecord {
    race_id: String,
    winner_task_id: String,
    winner_dispatch_id: String,
    preserved_losing_worktree_count: usize,
}

// Group before checking the run, time or shape. A second malformed
// event in this generation invalidates the decision, including on retry.
const DECISIONS: &str = "SELECT r.race_id, r.winner_task_id, r.settled_at, e.seq, e.projection_json
         FROM events e JOIN races r ON r.race_id=e.entity_id
         WHERE e.generation=?1 AND (?2 IS NULL OR e.entity_id=?2) AND e.event_type='race.winner_selected'
           AND r.winner_task_id IS NOT NULL AND r.settled_at>=r.created_at
         GROUP BY e.entity_id HAVING count(*)=1 AND e.run_id=r.run_id
           AND e.created_at=r.settled_at AND e.revision=2 AND e.seq>0
           AND length(CAST(e.projection_json AS BLOB))<=2048";

struct Decision {
    race: String,
    winner: String,
    time: i64,
    seq: i64,
    raw: String,
}

impl Decision {
    fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            race: row.get(0)?,
            winner: row.get(1)?,
            time: row.get(2)?,
            seq: row.get(3)?,
            raw: row.get(4)?,
        })
    }

    fn verified(&self, store: &OrchestrationStore) -> Result<(Candidate, usize)> {
        let record: SelectionRecord = serde_json::from_str(&self.raw).map_err(|_| corrupt())?;
        if record.race_id != self.race
            || record.winner_task_id != self.winner
            || !(1..=9_007_199_254_740_991).contains(&self.time)
        {
            return Err(corrupt());
        }
        let candidate = verify(store, &self.race, &self.winner, Some(self.time))?;
        if record.winner_dispatch_id != candidate.dispatch
            || record.preserved_losing_worktree_count >= candidate.contestants.len()
        {
            return Err(corrupt());
        }
        Ok((candidate, record.preserved_losing_worktree_count))
    }
}

fn validate_request(store: &OrchestrationStore, req: &Value, candidate: &Candidate) -> Result<()> {
    let pinned = ["expectedDispatchId", "generation", "runId"]
        .iter()
        .any(|key| req.get(*key).is_some());
    if pinned
        && (req["generation"].as_str() != Some(store.generation())
            || req["runId"] != candidate.run
            || req["expectedDispatchId"] != candidate.dispatch)
    {
        return Err(OrchestrationError::new(
            ErrorCode::PreviewStale,
            false,
            "orch.error.previewStale",
        ));
    }
    Ok(())
}

// A request id only proves that a selection once committed. Never release
// cached private paths for a different roster, dispatch or generation.
pub(in crate::orchestration) fn replay(
    store: &OrchestrationStore,
    req: &Value,
    cached: &Value,
) -> Result<()> {
    let race = req["raceId"].as_str().ok_or_else(corrupt)?;
    let decision = store
        .conn
        .query_row(DECISIONS, params![store.generation(), race], Decision::read)
        .optional()
        .map_err(|e| store_err("verify prior race selection", e))?
        .ok_or_else(corrupt)?;
    let (candidate, count) = decision.verified(store)?;
    validate_request(store, req, &candidate)?;
    let paths = cached["preservedLosingWorktrees"]
        .as_array()
        .ok_or_else(corrupt)?;
    if req["winnerTaskId"] != decision.winner
        || cached["raceId"] != race
        || cached["winnerTaskId"] != decision.winner
        || cached["winnerDispatchId"] != candidate.dispatch
        || cached.as_object().is_none_or(|object| object.len() != 4)
        || paths.len() != count
    {
        return Err(corrupt());
    }
    // Selection records an ordered subset of the losing roster. Replaying
    // that historical subset must not stat, recreate or delete any checkout.
    let mut losing = candidate
        .contestants
        .iter()
        .filter(|m| m.task_id != decision.winner);
    for path in paths {
        let value = path.as_str().ok_or_else(corrupt)?;
        if !losing.any(|m| m.worktree_path.to_str() == Some(value)) {
            return Err(corrupt());
        }
    }
    Ok(())
}

// Read the original receipt, never current directory contents. A historical
// count does not prove that the worktree still exists or that a merge ran.
fn selected_history(store: &OrchestrationStore, rows: &mut [Value]) {
    let mut positions = HashMap::new();
    for (i, row) in rows.iter_mut().enumerate() {
        let Some(fields) = row.as_object_mut() else {
            continue;
        };
        fields.remove("raceSelection");
        fields.remove("raceArtifact");
        if row["state"] == "completed" && row["openRaceId"].is_null() {
            if let Some(id) = row["id"].as_str() {
                positions
                    .entry(id.to_owned())
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some(i));
            }
        }
    }
    if positions.is_empty() {
        return;
    }
    let Ok(mut statement) = store.conn.prepare(DECISIONS) else {
        return;
    };
    let Ok(records) = statement.query_map(
        params![store.generation(), Option::<&str>::None],
        Decision::read,
    ) else {
        return;
    };
    let mut winners = Vec::new();
    for decision in records.flatten() {
        let Some(&Some(index)) = positions.get(&decision.winner) else {
            continue;
        };
        let Ok((candidate, count)) = decision.verified(store) else {
            continue;
        };
        if rows[index]["runId"] != candidate.run {
            continue;
        }
        if let Some(key) = artifact::lookup(index, &decision, &candidate) {
            winners.push(key);
        }
        rows[index]["raceSelection"] = json!({
            "raceId":decision.race, "dispatchId":candidate.dispatch, "selectedAtMs":decision.time, "eventSeq":decision.seq.to_string(),
            "contestantCount":candidate.contestants.len(),
            "preservedLosingWorktreeCount":count
        });
    }
    artifact::project(store, rows, &winners);
}

/// Only called on the private main subscription. A partial, invalid or
/// changing roster cannot block access to unrelated runs.
pub(in crate::orchestration) fn project(store: &OrchestrationStore, tasks: &mut Value) {
    let Some(rows) = tasks.as_array_mut() else {
        return;
    };
    selected_history(store, rows);
    for row in rows {
        let Some(fields) = row.as_object_mut() else {
            continue;
        };
        fields.remove("raceDispatchId");
        if row["state"] != "completed" {
            continue;
        }
        let (Some(race), Some(task)) = (row["openRaceId"].as_str(), row["id"].as_str()) else {
            continue;
        };
        if let Ok(candidate) = verify(store, race, task, None) {
            if row["runId"] == candidate.run {
                row["raceDispatchId"] = Value::String(candidate.dispatch);
            }
        }
    }
}

pub(in crate::orchestration) fn select(
    store: &mut OrchestrationStore,
    race: &str,
    winner: &str,
    supplied: Option<&[RaceContestant]>,
    request: Option<&Value>,
    now: i64,
) -> Result<RaceSelectionReceipt> {
    if store.conn.is_autocommit() {
        return store.atomic(|s| select(s, race, winner, supplied, request, now));
    }
    let candidate = verify(store, race, winner, None)?;
    if supplied.is_some_and(|members| members != candidate.contestants.as_slice()) {
        return Err(corrupt());
    }
    if let Some(req) = request {
        validate_request(store, req, &candidate)?;
    }
    let mut preserved = Vec::new();
    for member in &candidate.contestants {
        if member.task_id != winner
            && member
                .worktree_path
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir())
        {
            preserved.push(
                super::super::checkpoint_git::checked_path(&member.worktree_path)?.to_owned(),
            );
        }
    }
    let updated = store
        .conn
        .execute(
            "UPDATE races SET winner_task_id=?2,settled_at=?3
         WHERE race_id=?1 AND run_id=?4 AND winner_task_id IS NULL AND settled_at IS NULL",
            params![race, winner, now, candidate.run],
        )
        .map_err(|e| store_err("settle race winner", e))?;
    if updated != 1 {
        return Err(settled());
    }
    store
        .append_event(
            Some(&candidate.run),
            race,
            2,
            "race.winner_selected",
            &json!({"raceId":race,"winnerTaskId":winner,"winnerDispatchId":candidate.dispatch,
            "preservedLosingWorktreeCount":preserved.len()}),
            now,
        )
        .map_err(|e| store_msg_err(&e))?;
    Ok(RaceSelectionReceipt {
        race_id: race.to_owned(),
        winner_task_id: winner.to_owned(),
        winner_dispatch_id: candidate.dispatch,
        preserved_losing_worktrees: preserved,
    })
}
