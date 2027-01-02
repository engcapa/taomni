//! Resolve the caller's race inputs against the run before issuing or replaying
//! a receipt. Neither parsing nor the capability check touches a repository.
use super::*;
use serde_json::Value;
type Result<T> = std::result::Result<T, OrchestrationError>;

#[path = "race_start_replay.rs"]
mod replay;

struct Source {
    id: String,
    revision: String,
    registered_root: Option<PathBuf>,
}

pub(in crate::orchestration) struct Start {
    run: String,
    root: PathBuf,
    base: String,
    objective: String,
    models: Vec<String>,
    limit: u128,
    source: Option<Source>,
}

fn invalid() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidRunInput")
}

fn stale() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.previewStale")
}

fn text<'a>(params: &'a Value, key: &str) -> Result<&'a str> {
    params[key]
        .as_str()
        .filter(|s| !s.trim().is_empty() && !s.contains('\0'))
        .ok_or_else(invalid)
}

fn models(params: &Value) -> Result<Vec<String>> {
    let refused = || {
        OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.raceNeedsMultipleModels",
        )
    };
    let Some(items) = params["models"]
        .as_array()
        .filter(|list| (2..=3).contains(&list.len()))
    else {
        return Err(refused());
    };
    let mut inputs: Vec<String> = Vec::with_capacity(items.len());
    for item in items {
        let model = item.as_str().ok_or_else(refused)?;
        if model.is_empty()
            || model.trim() != model
            || model.len() > 200
            || model.chars().any(char::is_control)
            || inputs.iter().any(|prior| prior.eq_ignore_ascii_case(model))
        {
            return Err(refused());
        }
        inputs.push(model.to_owned());
    }
    Ok(inputs)
}

fn budget(params: &Value, bound: bool) -> Result<u128> {
    // Preserve the legacy omission default, never an explicit invalid value.
    if !bound && params.get("perModelBudgetNano").is_none() {
        return Ok(1_000_000_000);
    }
    let raw = params["perModelBudgetNano"].as_str().unwrap_or_default();
    raw.parse::<u128>()
        .ok()
        .filter(|n| *n > 0 && raw == n.to_string())
        .ok_or_else(|| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidBudget")
        })
}

impl Start {
    pub(in crate::orchestration) fn review(
        store: &OrchestrationStore,
        params: &Value,
    ) -> Result<Self> {
        const ORIGINAL: &[&str] = &[
            "runId",
            "repoRoot",
            "baseRef",
            "objective",
            "models",
            "perModelBudgetNano",
        ];
        const OWNER: &[&str] = &[
            "generation",
            "sourceTaskId",
            "sourceRevision",
            "humanConfirmed",
        ];
        let map = params.as_object().ok_or_else(invalid)?;
        let bound = OWNER.iter().any(|k| map.contains_key(*k));
        if map
            .keys()
            .any(|key| !ORIGINAL.contains(&key.as_str()) && !OWNER.contains(&key.as_str()))
        {
            return Err(invalid());
        }
        let run = text(params, "runId")?;
        let root = text(params, "repoRoot")?;
        let base = if !bound && !map.contains_key("baseRef") {
            "main"
        } else {
            text(params, "baseRef")?
        };
        let objective = text(params, "objective")?;
        if !Path::new(root).is_absolute()
            || Path::new(root)
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            || base.starts_with('-')
            || base.trim() != base
            || base.chars().any(char::is_control)
        {
            return Err(invalid());
        }
        let models = models(params)?;
        let limit = budget(params, bound)?;
        let (project, default_ref, goal): (String, String, String) = store
            .conn
            .query_row(
                "SELECT project_id,base_ref,objective FROM runs WHERE id=?1 AND state='active'
             AND lower(trim(lead_agent))<>'taomni built-in'",
                [run],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| store_err("verify race project", e))?
            .ok_or_else(stale)?;
        if project != root {
            return Err(stale());
        }
        let source = if bound {
            if params["generation"].as_str() != Some(store.generation())
                || params["humanConfirmed"] != true
                || objective != goal
            {
                return Err(stale());
            }
            let id = text(params, "sourceTaskId")?;
            let revision = text(params, "sourceRevision")?;
            // Pick the same latest checkout as the task projection. An
            // invalid checkout cannot fall back to an older inspection pin.
            let (requested,current,reference,origin): (String,i64,String,Option<String>) = store.conn.query_row(
                "SELECT t.requested_scope_json,t.revision,
                        COALESCE(w.base_commit,p.base_commit,?3),COALESCE(w.repo_root,p.repo_root)
                 FROM tasks t LEFT JOIN worktrees w ON w.rowid=(
                    SELECT candidate.rowid FROM worktrees candidate WHERE candidate.task_id=t.id
                    ORDER BY candidate.created_at DESC,candidate.rowid DESC LIMIT 1)
                 LEFT JOIN inspection_pins p ON p.run_id=t.run_id
                 WHERE t.id=?1 AND t.run_id=?2 AND COALESCE(json_extract(t.spec_json,'$.planOnly'),0)=0
                   AND (w.id IS NULL OR (w.run_id=t.run_id AND w.quarantined=0))",
                params![id,run,default_ref], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
            ).optional().map_err(|e|store_err("verify race source",e))?.ok_or_else(stale)?;
            if revision != current.to_string() || reference != base {
                return Err(stale());
            }
            if !serde_json::from_str::<Vec<String>>(&requested)
                .is_ok_and(|scope| scope.iter().any(|a| a == "worktree:write"))
            {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.scopeDenied",
                ));
            }
            Some(Source {
                id: id.to_owned(),
                revision: revision.to_owned(),
                registered_root: origin.map(PathBuf::from),
            })
        } else {
            // Legacy commands have no source proof and cannot supply another
            // task's checkout or revision in place of the run base.
            if base != default_ref {
                return Err(stale());
            }
            None
        };
        Ok(Self {
            run: run.to_owned(),
            root: PathBuf::from(root),
            base: base.to_owned(),
            objective: objective.to_owned(),
            models,
            limit,
            source,
        })
    }

    fn receipt(&self, race: &CreatedRace) -> Result<Value> {
        let Some(source) = &self.source else {
            // Keep the original unbound wire shape. The additional marker
            // belongs to the stored roster, not the legacy checkout receipt.
            let mut legacy = serde_json::to_value(race).map_err(|_| invalid())?;
            for member in legacy["contestants"].as_array_mut().ok_or_else(invalid)? {
                member
                    .as_object_mut()
                    .ok_or_else(invalid)?
                    .remove("providerDefault");
            }
            return Ok(legacy);
        };
        let contestants:Vec<Value> = race.contestants.iter().zip(&self.models)
            .map(|(member,input)|json!({"taskId":member.task_id,"inputModel":input,"budgetLimitNano":member.budget_limit_nano}))
            .collect();
        Ok(
            json!({"raceId":race.race_id,"runId":race.run_id,"sourceTaskId":source.id,
            "sourceRevision":source.revision,"contestants":contestants}),
        )
    }

    pub(in crate::orchestration) fn execute(
        self,
        store: &mut OrchestrationStore,
        data_dir: Option<&Path>,
        now: i64,
    ) -> Result<(u64, Value, Option<&'static str>, String)> {
        // Check canonical repository identity only for a new operation. A
        // duplicate request must never run Git or create a second checkout.
        if let Some(registered) = self
            .source
            .as_ref()
            .and_then(|s| s.registered_root.as_ref())
        {
            if !registered.is_absolute()
                || std::fs::canonicalize(registered).map_err(|_| stale())?
                    != std::fs::canonicalize(&self.root).map_err(|_| stale())?
            {
                return Err(stale());
            }
        }
        let base = data_dir
            .map(|d| d.join("race-worktrees"))
            .unwrap_or_else(|| std::env::temp_dir().join("taomni-race-worktrees"));
        let race = create_multi_model_race_in_store(
            store,
            &base,
            &self.root,
            &self.run,
            &self.base,
            &self.objective,
            &self.models,
            self.limit,
            now,
        )?;
        let seq = store
            .watermark_seq()
            .map_err(|e| super::super::scheduler::store_msg_err(&e))?;
        let result = self.receipt(&race)?;
        Ok((seq, result, None, race.race_id))
    }
}

#[cfg(test)]
#[path = "race_start_tests.rs"]
mod tests;
