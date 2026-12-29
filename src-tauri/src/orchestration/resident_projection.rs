//! Only the authenticated main desktop sees count-only delivery states.
//! "Written" means flushed to the original pipe, not tool execution.
use super::*;
use record::{Envelope, Phase};
use serde::Serialize;

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    generation: String,
    run_id: String,
    task_id: String,
    dispatch_id: String,
    attempt: i64,
    waiting: u32,
    recorded: u32,
    written: u32,
    recovered: u32,
    uncertain: u32,
    blocked: u32,
}

impl Summary {
    fn observe(
        &mut self,
        link: record::Link,
        state: &str,
        consumed: bool,
        live: bool,
    ) -> Result<()> {
        let counter = match (link.phase, consumed) {
            (Phase::Waiting, false) if live && state == "open" => &mut self.waiting,
            (Phase::Waiting, false) if live && matches!(state, "allowed" | "denied") => {
                &mut self.recorded
            }
            (Phase::Writing | Phase::Unknown, true) => &mut self.uncertain,
            (Phase::Written, true)
                if link.decision.is_some_and(|s| s > 0)
                    && matches!(state, "allowed" | "denied") =>
            {
                if link.recovered {
                    self.recovered = self.recovered.checked_add(1).ok_or_else(stale)?;
                }
                &mut self.written
            }
            _ => &mut self.blocked,
        };
        *counter = counter.checked_add(1).ok_or_else(stale)?;
        Ok(())
    }
}

impl OrchestrationStore {
    pub(in crate::orchestration) fn project_resident_permissions(
        &self,
        tasks: &mut Value,
    ) -> Result<()> {
        let Some(tasks) = tasks.as_array_mut() else {
            return Ok(());
        };
        let mut statement=self.conn.prepare(
            "SELECT a.task_id,a.dispatch_id,d.attempt_seq,a.state,a.consumed_at IS NOT NULL,
                (t.active_dispatch_id=d.id AND a.request_binding=CAST(d.epoch AS TEXT)
                    AND d.state='active' AND d.fenced_at IS NULL AND d.slot_held=1
                    AND r.state='active' AND a.expires_at>?1),a.action_binding_json,a.run_id,d.agent_id
             FROM approvals a JOIN dispatches d ON d.id=a.dispatch_id AND d.task_id=a.task_id
             JOIN tasks t ON t.id=d.task_id AND t.attempt_count=d.attempt_seq AND t.agent_id=d.agent_id
             JOIN runs r ON r.id=t.run_id AND r.id=a.run_id
             WHERE a.command GLOB 'provider.*' AND (t.active_dispatch_id IS NULL OR t.active_dispatch_id=d.id)
               AND CASE WHEN json_valid(a.action_binding_json)
                 THEN json_extract(a.action_binding_json,'$.acpResident.generation')=?2
                   OR json_extract(a.action_binding_json,'$.claudeResident.generation')=?2
                   OR json_extract(a.action_binding_json,'$.codexResident.generation')=?2 ELSE 0 END"
        ).map_err(|_|stale())?;
        let mut rows = statement
            .query(params![now_ms(), self.generation()])
            .map_err(|_| stale())?;
        let mut groups: HashMap<String, (&'static str, Summary)> = HashMap::new();
        while let Some(row) = rows.next().map_err(|_| stale())? {
            let raw: String = row.get(6).map_err(|_| stale())?;
            let Ok(binding) = serde_json::from_str::<Envelope>(&raw) else {
                continue;
            };
            let provider = crate::orchestration::usage_ledger::canonical_provider_instance(
                &row.get::<_, String>(8).map_err(|_| stale())?,
            );
            let (field, link) = match (
                provider.as_str(),
                binding.acp_resident,
                binding.codex_resident,
                binding.claude_resident,
            ) {
                ("acp", Some(link), None, None) => ("acpResident", link),
                ("codex", None, Some(link), None) => ("codexResident", link),
                ("claude-code", None, None, Some(link)) => ("claudeResident", link),
                _ => continue,
            };
            let id: String = row.get(0).map_err(|_| stale())?;
            let dispatch_id: String = row.get(1).map_err(|_| stale())?;
            let attempt: i64 = row.get(2).map_err(|_| stale())?;
            let run_id: String = row.get(7).map_err(|_| stale())?;
            let (_, data) = groups.entry(id.clone()).or_insert_with(|| {
                (
                    field,
                    Summary {
                        generation: self.generation().into(),
                        task_id: id,
                        run_id,
                        dispatch_id,
                        attempt,
                        ..Default::default()
                    },
                )
            });
            data.observe(
                link,
                &row.get::<_, String>(3).map_err(|_| stale())?,
                row.get(4).map_err(|_| stale())?,
                row.get::<_, Option<bool>>(5).map_err(|_| stale())? == Some(true),
            )?;
        }
        for task in tasks {
            if let Some((field, data)) = task["id"].as_str().and_then(|id| groups.remove(id)) {
                task[field] = json!(data);
            }
        }
        Ok(())
    }
}
