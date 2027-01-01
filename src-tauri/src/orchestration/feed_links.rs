//! Give the private task feed bounded registration keys. No filesystem or
//! host access is implied by a row in the local orchestration registry.
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::HashMap;

#[cfg(test)]
#[path = "feed_links_tests.rs"]
mod tests;

const LIMIT: usize = 16;

// dispatches.worktree_id is a reservation. Only a separate, successfully
// provisioned worktree with the same pinned source represents an attempt.
const WORKTREES: &str = "
    SELECT t.run_id,t.id,w.id
    FROM worktrees w
    JOIN dispatches d ON d.id=w.owner_dispatch_id AND d.task_id=w.task_id
    JOIN tasks t ON t.id=d.task_id AND t.run_id=w.run_id
    JOIN runs r ON r.id=t.run_id
    WHERE r.coordinator_principal='desktop-human' AND r.state IN ('active','settled')
      AND w.quarantined=0 AND d.environment_id='local'
      AND w.id='wt-'||d.id AND length(CAST(w.id AS BLOB))=40
      AND w.repo_root=r.pinned_repo_root AND length(trim(w.repo_root))>0
      AND length(trim(w.worktree_path))>0 AND w.worktree_path<>w.repo_root
      AND w.base_commit=r.pinned_base_commit AND length(CAST(w.base_commit AS BLOB))=40
      AND w.base_commit NOT GLOB '*[^0-9a-f]*' AND instr(w.base_commit,char(0))=0
      AND typeof(w.created_at)='integer' AND w.created_at>=d.created_at
    ORDER BY w.created_at DESC,w.id";

const WATCHES: &str = "
    SELECT t.run_id,t.id,p.pr_key
    FROM pr_watches p
    JOIN tasks t ON t.id=p.task_id AND t.run_id=p.run_id
    JOIN runs r ON r.id=t.run_id
    WHERE r.coordinator_principal='desktop-human' AND r.state IN ('active','settled')
      AND t.parent_task_id IS NULL AND length(trim(r.pinned_repo_root))>0
      AND p.host='github.com' AND typeof(p.pr_number)='integer'
      AND p.pr_number BETWEEN 1 AND 9999999999 AND p.pr_key=p.repo_id||'#'||p.pr_number
      AND length(CAST(p.pr_key AS BLOB))<=268
      AND length(CAST(p.head_oid AS BLOB))=40 AND instr(p.head_oid,char(0))=0
      AND p.head_oid NOT GLOB '*[^0-9a-fA-F]*'
      AND typeof(p.updated_at_ms)='integer'
    ORDER BY p.updated_at_ms DESC,p.pr_key";

fn worktree(id: &str) -> bool {
    id.strip_prefix("wt-disp-").is_some_and(|suffix| {
        suffix.len() == 32
            && suffix
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    })
}

fn watch(key: &str) -> bool {
    let Some((repo, _)) = key.rsplit_once('#') else {
        return false;
    };
    if !super::pr_poll::valid_repo(repo) {
        return false;
    }
    let lower = repo.to_ascii_lowercase();
    ![
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "glpat-",
        "xoxb-",
    ]
    .iter()
    .any(|s| lower.contains(s))
        && !lower
            .split('/')
            .any(|s| s.starts_with("sk-") && s.len() >= 19)
}

#[derive(Default)]
struct Keys {
    worktrees: Vec<String>,
    watches: Vec<String>,
    more_worktrees: bool,
    more_watches: bool,
}

pub(super) fn project(conn: &Connection, tasks: &mut Value) -> rusqlite::Result<()> {
    let Some(tasks) = tasks.as_array_mut() else {
        return Ok(());
    };
    if tasks.is_empty() {
        return Ok(());
    }
    let by_task: HashMap<(&str, &str), usize> = tasks
        .iter()
        .enumerate()
        .filter_map(|(i, t)| Some(((t["runId"].as_str()?, t["id"].as_str()?), i)))
        .collect();
    let mut projected: Vec<Keys> = tasks.iter().map(|_| Keys::default()).collect();
    for (sql, is_tree) in [(WORKTREES, true), (WATCHES, false)] {
        let mut stmt = conn.prepare(sql)?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let (Ok(run), Ok(task), Ok(key)) = (
                row.get_ref(0)?.as_str(),
                row.get_ref(1)?.as_str(),
                row.get_ref(2)?.as_str(),
            ) else {
                continue;
            };
            let Some(&index) = by_task.get(&(run, task)) else {
                continue;
            };
            let keys = &mut projected[index];
            let (values, omitted) = if is_tree {
                if keys.more_worktrees || !worktree(key) {
                    continue;
                }
                (&mut keys.worktrees, &mut keys.more_worktrees)
            } else {
                if keys.more_watches || !watch(key) {
                    continue;
                }
                (&mut keys.watches, &mut keys.more_watches)
            };
            if values.len() < LIMIT {
                values.push(key.to_owned())
            } else {
                *omitted = true
            }
        }
    }
    for (task, k) in tasks.iter_mut().zip(projected) {
        let Some(obj) = task.as_object_mut() else {
            continue;
        };
        obj.remove("feedLinks");
        if !k.worktrees.is_empty() || !k.watches.is_empty() {
            obj.insert(
                "feedLinks".to_owned(),
                json!({
                    "worktrees":k.worktrees,"pullRequests":k.watches,
                    "moreWorktrees":k.more_worktrees,"morePullRequests":k.more_watches
                }),
            );
        }
    }
    Ok(())
}
