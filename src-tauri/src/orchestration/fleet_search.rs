//! Bounded FTS5 search over actual Fleet metadata, never personal data, task
//! specs, mailbox bodies, or event projections. Build a private transient
//! index from the authorized Run only; no unbounded/global history index.
use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError};
use super::domain_auth::is_desktop_human;
use super::executor::EphemeralSecretFilter;
use super::policy::GrantScope;
use super::store::OrchestrationStore;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

const PER_SOURCE: usize = 256;
const MAX_RESULTS: u64 = 50;
fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.historyNotGranted",
    )
}
fn invalid() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidQuery")
}
fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.historySearchUnavailable",
    )
}

fn literal_match(query: &str) -> Result<String, OrchestrationError> {
    if query.is_empty() || query.len() > 256 || query.chars().any(char::is_control) {
        return Err(invalid());
    }
    let terms = query.split_whitespace().collect::<Vec<_>>();
    if terms.is_empty()
        || terms.len() > 8
        || !terms
            .iter()
            .all(|term| term.chars().any(char::is_alphanumeric))
    {
        return Err(invalid());
    }
    // FTS syntax belongs to the Core, not to request input. All user terms
    // are literal quoted phrases combined by AND; no column/raw operators.
    Ok(terms
        .iter()
        .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" AND "))
}

fn authorize_run(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    grant: &GrantScope,
    run_id: &str,
    human_confirmed: bool,
) -> Result<(), OrchestrationError> {
    if run_id.is_empty() || run_id.len() > 128 {
        return Err(denied());
    }
    let authorized = if is_desktop_human(principal) {
        if !human_confirmed {
            return Err(OrchestrationError::new(
                ErrorCode::HumanRequired,
                false,
                "orch.error.humanRequired",
            ));
        }
        store
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE id=?1 AND coordinator_principal=?2)",
                params![run_id, principal.subject],
                |r| r.get::<_, bool>(0),
            )
            .map_err(|_| unavailable())?
    } else {
        // A worktree-read or search.local grant never infers run-history
        // authority. The exact separate destination must be in the live grant.
        let Some(dispatch) = principal.dispatch_id.as_deref() else {
            return Err(denied());
        };
        if !grant
            .permitted_destinations
            .contains(&format!("history:run:{run_id}"))
        {
            return Err(denied());
        }
        let actual: Option<String> = store.conn.query_row("SELECT t.run_id FROM dispatches d JOIN tasks t ON t.id=d.task_id WHERE d.id=?1 AND d.state='active' AND d.fenced_at IS NULL",[dispatch],|r|r.get(0)).optional().map_err(|_| unavailable())?;
        actual.as_deref() == Some(run_id)
    };
    if !authorized {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn search_authorized(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    grant: &GrantScope,
    params: &Value,
    epoch: u64,
) -> Result<Value, OrchestrationError> {
    let run_id = params["runId"].as_str().ok_or_else(denied)?;
    authorize_run(
        store,
        principal,
        grant,
        run_id,
        params["humanConfirmed"] == true,
    )?;
    let query = params["query"].as_str().ok_or_else(invalid)?;
    let limit = match params.get("maxResults") {
        None => MAX_RESULTS,
        Some(v) => v
            .as_u64()
            .filter(|v| (1..=MAX_RESULTS).contains(v))
            .ok_or_else(invalid)?,
    };
    search_metadata(store, run_id, query, limit, epoch)
}

fn query_rows(
    store: &OrchestrationStore,
    sql: &str,
    run_id: &str,
) -> Result<Vec<(String, String)>, OrchestrationError> {
    store
        .conn
        .prepare(sql)
        .and_then(|mut stmt| {
            stmt.query_map([run_id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(|_| unavailable())
}

fn search_metadata(
    store: &OrchestrationStore,
    run_id: &str,
    query: &str,
    limit: u64,
    epoch: u64,
) -> Result<Value, OrchestrationError> {
    let expression = literal_match(query.trim())?;
    let index = Connection::open_in_memory().map_err(|_| unavailable())?;
    index.execute_batch("CREATE VIRTUAL TABLE history_index USING fts5(source UNINDEXED, entity UNINDEXED, body, tokenize='unicode61');").map_err(|_| unavailable())?;
    let filter = EphemeralSecretFilter::new(epoch, vec![]);
    let mut indexed = 0_usize;
    let mut excluded = 0_usize;
    let mut truncated = false;
    // Fixed columns and per-source row bounds. Event projections, task specs,
    // credentials, mail, outputs and personal sources never enter the index.
    for (source, sql) in [
        (
            "run",
            "SELECT id,substr(objective,1,4096) FROM runs WHERE id=?1",
        ),
        (
            "task",
            "SELECT id,substr(title,1,1024)||' '||state FROM tasks WHERE run_id=?1 ORDER BY updated_at DESC,id LIMIT 257",
        ),
        (
            "event",
            "SELECT CAST(seq AS TEXT),event_type FROM events WHERE run_id=?1 ORDER BY seq DESC LIMIT 257",
        ),
    ] {
        let records = query_rows(store, sql, run_id)?;
        truncated |= records.len() > PER_SOURCE;
        for (entity, body) in records.into_iter().take(PER_SOURCE) {
            // Do not use the search endpoint as a secret-detection oracle for
            // known key markers, and never return the indexed body itself.
            if super::search_projection::restricted(&body, &filter)
                || super::search_projection::restricted(&entity, &filter)
            {
                excluded += 1;
                continue;
            }
            index
                .execute(
                    "INSERT INTO history_index(source,entity,body) VALUES(?1,?2,?3)",
                    params![source, entity, body],
                )
                .map_err(|_| unavailable())?;
            indexed += 1;
        }
    }
    let mut statement = index.prepare("SELECT source,entity FROM history_index WHERE history_index MATCH ?1 ORDER BY bm25(history_index),source,entity LIMIT ?2").map_err(|_| unavailable())?;
    let hits = statement
        .query_map(params![expression, limit as i64 + 1], |r| {
            Ok(json!({"source":r.get::<_,String>(0)?,"entityId":r.get::<_,String>(1)?}))
        })
        .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
        .map_err(|_| unavailable())?;
    let more = hits.len() as u64 > limit;
    Ok(
        json!({"action":"search.history","runId":run_id,"index":"transient_fts5_metadata","indexed":indexed,"excluded":excluded,
        "sourceTruncated":truncated,"moreResults":more,"hits":hits.into_iter().take(limit as usize).collect::<Vec<_>>()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};
    #[test]
    fn history_fts_indexes_only_bound_run_metadata() {
        let mut store = OrchestrationStore::open_in_memory("g").unwrap();
        let run = |store: &mut OrchestrationStore, objective: &str| {
            store
                .create_run(
                    "owner",
                    &CreateRunParams {
                        project_id: "p".into(),
                        base_ref: "main".into(),
                        objective: objective.into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    1,
                )
                .unwrap()
                .0
        };
        let own = run(&mut store, "needle topic");
        let other = run(&mut store, "foreign needle");
        let task = store
            .create_task(
                &CreateTaskParams {
                    run_id: own.clone(),
                    title: "needle task".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({"text":"spec-private"}),
                    requested_scope: vec![],
                    branch: None,
                },
                2,
            )
            .unwrap()
            .0;
        store
            .append_event(
                Some(&own),
                &task,
                1,
                "needle.event",
                &json!({"private":"projection-private"}),
                3,
            )
            .unwrap();
        store
            .append_event(Some(&other), &other, 1, "foreign.event", &json!({}), 4)
            .unwrap();
        let results = search_metadata(&store, &own, "needle", 50, 1).unwrap();
        let hits = results["hits"].as_array().unwrap();
        assert!(
            hits.iter()
                .any(|h| h["source"] == "run" && h["entityId"] == own)
        );
        assert!(
            hits.iter()
                .any(|h| h["source"] == "task" && h["entityId"] == task)
        );
        assert!(hits.iter().any(|h| h["source"] == "event"));
        assert!(!results.to_string().contains("needle topic"));
        for term in [
            "foreign",
            "spec-private",
            "projection-private",
            "needle OR foreign",
        ] {
            assert!(
                search_metadata(&store, &own, term, 50, 1).unwrap()["hits"]
                    .as_array()
                    .unwrap()
                    .is_empty(),
                "{term}"
            );
        }
        assert!(search_metadata(&store, &own, "needle", 1, 1).unwrap()["moreResults"] == true);
    }
}
