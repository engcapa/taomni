//! Explicit owner-selected metadata indexes. Every transaction services at
//! most one bounded page and requires the exact source revision. No scan is
//! left running between pages. Only the owner can resume after interruption.
use super::{
    contract::{ErrorCode, OrchestrationError},
    executor::EphemeralSecretFilter,
    search_projection::restricted,
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc};
use uuid::Uuid;

mod cross;
mod schema;
mod terms;
pub(super) use cross::Groups;
pub(super) use schema::{forget_run, migrate, recover, scrub};
#[cfg(test)]
mod tests;
const COMMAND: &str = "orchestration_history_search";
type Result<T> = std::result::Result<T, OrchestrationError>;

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.historyNotGranted",
    )
}
fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.historySearchUnavailable",
    )
}
fn changed() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::PreviewStale,
        false,
        "orch.error.historyIndexChanged",
    )
}
fn invalid() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidQuery")
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Source {
    Objective,
    Tasks,
    Events,
    Sessions,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Self::Objective => "objective",
            Self::Tasks => "tasks",
            Self::Events => "events",
            Self::Sessions => "sessions",
        }
    }
}
const SOURCES: [Source; 4] = [
    Source::Objective,
    Source::Tasks,
    Source::Events,
    Source::Sessions,
];

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Binding {
    source: Source,
    index_ref: String,
    revision: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    run_id: String,
    command: Command,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Command {
    Status {},
    Cross {
        subscription_id: String,
        context: String,
        action: cross::Action,
    },
    Start {
        source: Source,
        previous: Option<Binding>,
        confirmed: bool,
    },
    Continue {
        current: Binding,
    },
    Forget {
        current: Binding,
        confirmed: bool,
    },
    Query {
        indexes: Vec<Binding>,
        query: String,
    },
}

struct Index {
    binding: Binding,
    state: String,
    position: String,
    indexed: i64,
    excluded: i64,
    terms: i64,
}

impl Index {
    fn load(s: &OrchestrationStore, run: &str, source: Source) -> Result<Option<Self>> {
        s.conn
            .query_row(
                "SELECT index_ref,revision,state,position,indexed,excluded,terms
             FROM history_indexes WHERE generation=?1 AND run_id=?2 AND source=?3",
                params![s.generation(), run, source.name()],
                |r| {
                    Ok(Self {
                        binding: Binding {
                            source,
                            index_ref: r.get(0)?,
                            revision: r.get(1)?,
                        },
                        state: r.get(2)?,
                        position: r.get(3)?,
                        indexed: r.get(4)?,
                        excluded: r.get(5)?,
                        terms: r.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(|_| unavailable())
    }

    fn current(s: &OrchestrationStore, run: &str, expected: &Binding) -> Result<Self> {
        Self::load(s, run, expected.source)?
            .filter(|row| row.binding == *expected)
            .ok_or_else(changed)
    }

    fn status(&self) -> Value {
        json!({"source":self.binding.source,"indexRef":self.binding.index_ref,
            "revision":self.binding.revision,"state":self.state,
            "indexed":self.indexed,"excluded":self.excluded})
    }

    fn audit(&self, s: &OrchestrationStore, decision: &str) -> Result<()> {
        s.conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'desktop:main',?2,?3,?4,?5)",
                params![
                    self.binding.index_ref,
                    format!("history.index.{}", self.binding.source.name()),
                    decision,
                    self.state,
                    now_ms()
                ],
            )
            .map_err(|_| unavailable())?;
        Ok(())
    }

    fn start(
        s: &OrchestrationStore,
        run: &str,
        source: Source,
        previous: Option<&Binding>,
    ) -> Result<Self> {
        let old = Self::load(s, run, source)?;
        if old.as_ref().map(|index| &index.binding) != previous {
            return Err(changed());
        }
        if let Some(index) = old {
            schema::erase(&s.conn, &index.binding.index_ref)?;
            index.audit(s, "rebuild")?;
        }
        let id = Uuid::new_v4().to_string();
        let inserted=s.conn.execute(
            "INSERT INTO history_indexes(run_id,source,generation,index_ref,revision,state,position,indexed,excluded,terms)
             SELECT ?1,?2,?3,?4,1,'partial','',0,0,0 WHERE (SELECT COUNT(*) FROM history_indexes)<32",
            params![run,source.name(),s.generation(),id]
        ).map_err(|_|unavailable())?;
        if inserted != 1 {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.historyIndexCapacity",
            ));
        }
        let index = Self::load(s, run, source)?.ok_or_else(unavailable)?;
        index.audit(s, "confirmed")?;
        Ok(index)
    }
}

impl Request {
    fn apply(&self, s: &OrchestrationStore, vault: u64) -> Result<Value> {
        let run = &self.run_id;
        if self.generation!=s.generation()||run.is_empty()||run.len()>128
            || !s.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE id=?1 AND coordinator_principal='desktop-human'
                   AND state IN ('active','settled'))",
                [run],|r|r.get::<_,bool>(0)
            ).map_err(|_|denied())?{return Err(denied());}
        let filter = EphemeralSecretFilter::new(vault, vec![]);
        let mut hits = None;
        match &self.command {
            Command::Status {} => {}
            Command::Start {
                source,
                previous,
                confirmed: true,
            } => {
                Index::start(s, run, *source, previous.as_ref())?.advance(s, run, &filter)?;
            }
            Command::Continue { current } => {
                Index::current(s, run, current)?.advance(s, run, &filter)?;
            }
            Command::Forget {
                current,
                confirmed: true,
            } => {
                let row = Index::current(s, run, current)?;
                schema::erase(&s.conn, &row.binding.index_ref)?;
                row.audit(s, "forgotten")?;
            }
            Command::Query { indexes, query } => {
                if indexes.is_empty()
                    || indexes.len() > 4
                    || indexes
                        .iter()
                        .map(|i| i.source)
                        .collect::<BTreeSet<_>>()
                        .len()
                        != indexes.len()
                {
                    return Err(invalid());
                }
                let mut result = Vec::new();
                for selected in indexes {
                    let row = Index::current(s, run, selected)?;
                    result.push(row.query_for_owner(s, run, query, &filter)?);
                }
                hits = Some(result);
            }
            _ => return Err(denied()),
        }
        let mut rows = Vec::new();
        for source in SOURCES {
            if let Some(row) = Index::load(s, run, source)? {
                rows.push(row.status())
            }
        }
        Ok(json!({"generation":self.generation,"runId":run,"indexes":rows,"results":hits}))
    }
}

pub(crate) async fn execute(
    owner: Arc<OrchestrationService>,
    window: &str,
    request: Request,
) -> Result<Value> {
    if window != "main" || !owner.is_primary_writer() {
        return Err(denied());
    }
    let epoch = owner.capture_request_epoch(COMMAND)?;
    if let Command::Cross {
        subscription_id,
        context,
        action,
    } = request.command
    {
        let caller = cross::Caller {
            subscription_id,
            context,
            run_id: request.run_id,
            generation: request.generation,
            epoch,
        };
        return cross::execute(owner, caller, action).await;
    }
    let host = owner.clone();
    let view = tokio::task::spawn_blocking(move || {
        host.commit_admitted(COMMAND, epoch, |s| request.apply(s, epoch))
    })
    .await
    .map_err(|_| unavailable())??;
    let _guard = owner.authority_guard(COMMAND, epoch)?;
    Ok(view)
}
