use super::*;

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitWorktree {
    path: String,
    head: Option<String>,
    branch: Option<String>,
    main: bool,
    current: bool,
    bare: bool,
    locked: Option<String>,
    prunable: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WorktreeAction {
    Add {
        path: String,
        revision: String,
        branch: Option<String>,
        detached: bool,
    },
    Move {
        target: GitWorktree,
        destination: String,
    },
    Lock {
        target: GitWorktree,
    },
    Unlock {
        target: GitWorktree,
    },
    Remove {
        target: GitWorktree,
    },
}

#[tauri::command]
pub async fn git_list_worktrees(repo_root: String) -> Result<Vec<GitWorktree>, String> {
    blocking(move || list_worktrees(&git_cwd_path(&repo_root))).await
}

#[tauri::command]
pub async fn git_update_worktree(repo_root: String, action: WorktreeAction) -> Result<(), String> {
    blocking(move || update_worktree(&git_cwd_path(&repo_root), action)).await
}

// NUL delimiters keep tabs, newlines, spaces and non-ASCII path names intact.
// A lock without a reason is different from an unlocked checkout.
fn parse_worktrees(output: &str) -> Vec<GitWorktree> {
    let mut rows = Vec::new();
    for record in output.split("\0\0") {
        let mut fields = record.split('\0');
        let Some(path) = fields.next().and_then(|s| s.strip_prefix("worktree ")) else {
            continue;
        };
        let mut row = GitWorktree {
            path: path.to_owned(),
            main: rows.is_empty(),
            ..Default::default()
        };
        for field in fields {
            let (name, value) = field.split_once(' ').unwrap_or((field, ""));
            match name {
                "branch" => row.branch = Some(value.trim_start_matches("refs/heads/").into()),
                "HEAD" if !value.bytes().all(|b| b == b'0') => row.head = Some(value.into()),
                "bare" => row.bare = true,
                "locked" => row.locked = Some(value.into()),
                "prunable" => row.prunable = Some(value.into()),
                _ => {}
            }
        }
        rows.push(row);
    }
    rows
}

fn list_worktrees(root: &Path) -> Result<Vec<GitWorktree>, String> {
    let output = run_git_in(Some(root), ["worktree", "list", "--porcelain", "-z"])?;
    let mut rows = parse_worktrees(&output);
    let root = fs::canonicalize(root).map_err(|e| e.to_string())?;
    for row in &mut rows {
        row.current = fs::canonicalize(&row.path).is_ok_and(|path| path == root);
    }
    if !rows.iter().any(|row| row.current) {
        return Err("Select a Git worktree root before managing worktrees".into());
    }
    Ok(rows)
}

fn required(value: &str) -> Result<&str, String> {
    if value.trim().is_empty() || value.starts_with('-') {
        return Err("Provide a non-empty worktree path or reference without a leading dash".into());
    }
    Ok(value)
}

fn update_worktree(root: &Path, action: WorktreeAction) -> Result<(), String> {
    use WorktreeAction::*;
    let rows = list_worktrees(root)?;
    let target = match &action {
        Add {
            path,
            revision,
            branch,
            detached,
        } => {
            let mut args = vec!["worktree", "add"];
            if *detached && branch.is_some() {
                return Err("A detached worktree cannot create a branch".into());
            }
            if let Some(name) = branch {
                args.extend(["-b", required(name)?]);
            } else if *detached {
                args.push("--detach");
            } else {
                // Avoid silently detaching when an existing branch was requested.
                run_git_in(
                    Some(root),
                    [
                        "show-ref",
                        "--verify",
                        "--quiet",
                        &format!("refs/heads/{}", required(revision)?),
                    ],
                )
                .map_err(|_| "Select an existing local branch".to_owned())?;
            }
            args.extend(["--", required(path)?, required(revision)?]);
            return run_git_in(Some(root), args).map(|_| ());
        }
        Move { target, .. } | Lock { target } | Unlock { target } | Remove { target } => target,
    };
    // Revalidate the exact row the user saw before a menu or confirmation opened.
    if !rows.contains(target) {
        return Err("Worktree changed. Refresh the list and retry.".into());
    }
    if target.main || target.bare {
        return Err("Cannot change the main worktree".into());
    }
    let path = target.path.as_str();
    let args = match &action {
        Unlock { .. } => vec!["worktree", "unlock", "--", path],
        _ if target.locked.is_some() => return Err("Unlock the worktree first".into()),
        Lock { .. } => vec!["worktree", "lock", "--", path],
        _ if target.current => return Err("Cannot move or remove the current worktree".into()),
        Move { destination, .. } => vec!["worktree", "move", "--", path, required(destination)?],
        // Removing an absent worktree prunes only its own record. Never force
        // removal or prune unrelated checkouts on offline volumes.
        Remove { .. } => vec!["worktree", "remove", "--", path],
        Add { .. } => unreachable!(),
    };
    run_git_in(Some(root), args).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::WorktreeAction::*;
    use super::*;

    #[test]
    fn parses_unborn_detached_bare_and_optional_reasons() {
        let rows = parse_worktrees(concat!(
            "worktree /main\0HEAD 0000\0branch refs/heads/main\0\0",
            "worktree /two\n行\0HEAD a12\0detached\0locked\0\0",
            "worktree /missing\0prunable no longer found\0\0worktree /bare\0bare\0\0"
        ));
        assert!(rows[0].main && rows[0].head.is_none());
        assert_eq!(rows[0].branch.as_deref(), Some("main"));
        assert_eq!(rows[1].path, "/two\n行");
        assert_eq!(rows[1].locked.as_deref(), Some(""));
        assert!(rows[1].branch.is_none());
        assert_eq!(rows[2].prunable.as_deref(), Some("no longer found"));
        assert!(rows[3].bare);
    }

    #[test]
    fn manages_real_linked_checkouts_without_forcing_or_retargeting() {
        let dir = tempfile::tempdir().unwrap();
        let root = &dir.path().join("main");
        fs::create_dir(root).unwrap();
        run_git_in(Some(root), ["init", "-b", "main"]).unwrap();
        run_git_in(
            Some(root),
            [
                "-c",
                "user.name=QA",
                "-c",
                "user.email=qa@example.org",
                "commit",
                "--allow-empty",
                "-m",
                "init",
            ],
        )
        .unwrap();
        let row = || list_worktrees(root).unwrap().pop().unwrap();
        let run = |action| update_worktree(root, action);
        assert!(run(Remove { target: row() }).is_err());
        let add = |revision: &str, branch: Option<&str>, detached| Add {
            path: "../linked tree".into(),
            revision: revision.into(),
            branch: branch.map(String::from),
            detached,
        };
        assert!(run(add("--force", None, true)).is_err());
        assert!(run(add("main", None, false)).is_err());
        run(add("HEAD", Some("feature/test"), false)).unwrap();
        let linked = dir.path().join("linked tree");
        let current = list_worktrees(&linked).unwrap().pop().unwrap();
        assert!(current.current && !current.main);
        assert!(update_worktree(&linked, Remove { target: current }).is_err());
        let stale = row();
        run(Lock { target: row() }).unwrap();
        assert!(run(Remove { target: stale }).is_err());
        assert!(run(Remove { target: row() }).is_err());
        run(Unlock { target: row() }).unwrap();
        run(Move {
            target: row(),
            destination: "../moved".into(),
        })
        .unwrap();
        let dirty = dir.path().join("moved/untracked");
        fs::write(&dirty, "keep").unwrap();
        assert!(run(Remove { target: row() }).is_err());
        assert_eq!(fs::read_to_string(&dirty).unwrap(), "keep");
        fs::remove_file(dirty).unwrap();
        run(Remove { target: row() }).unwrap();
        run(add("feature/test", None, false)).unwrap();
        assert_eq!(row().branch.as_deref(), Some("feature/test"));
        run(Remove { target: row() }).unwrap();
        run(add("HEAD", None, true)).unwrap();
        assert!(row().branch.is_none());
        fs::remove_dir_all(linked).unwrap();
        assert!(row().prunable.is_some());
        run(Remove { target: row() }).unwrap();
        assert_eq!(list_worktrees(root).unwrap().len(), 1);
    }
}
