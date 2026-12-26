//! Single-ref, fast-forward-only smart HTTP push to github.com. Credentials live only
//! in the HTTPS client. No git remote helper, inherited proxy or repository hook.
use super::*;
use reqwest::Client;
use std::io::{Read, Write};
use std::process::{Command, Stdio};

async fn read(response: reqwest::Response) -> Result<Value> {
    let mut res = response.error_for_status().map_err(|_| unknown())?;
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| unknown())? {
        if bytes.len() + chunk.len() > 1024 * 1024 {
            return Err(unknown());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| unknown())
}
fn pack(root: &Path, parent: &str, head: &str) -> Result<Vec<u8>> {
    // Restrict the outgoing history to exactly the one reviewed commit.
    if !oid(head)
        || !oid(parent)
        || Git::run_safe_git(root, &["show", "-s", "--format=%P", head])? != parent
    {
        return Err(stale());
    }
    let mut child = Command::new("git")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .current_dir(root)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "pack-objects",
            "--stdout",
            "--revs",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| unavailable())?;
    const LIMIT: u64 = 16 * 1024 * 1024;
    let mut bytes = Vec::new();
    let read = child
        .stdin
        .take()
        .is_some_and(|mut input| writeln!(input, "{head}\n^{parent}").is_ok())
        && child
            .stdout
            .take()
            .is_some_and(|out| out.take(LIMIT + 1).read_to_end(&mut bytes).is_ok());
    if !read || bytes.len() as u64 > LIMIT {
        let _ = child.kill();
        let _ = child.wait();
        return Err(unavailable());
    }
    if !child.wait().is_ok_and(|s| s.success()) || !bytes.starts_with(b"PACK") {
        return Err(unavailable());
    }
    Ok(bytes)
}

pub(super) async fn apply(
    client: Client,
    token: &str,
    b: &Value,
    reconcile: bool,
    epoch: &std::sync::atomic::AtomicU64,
) -> Result<Value> {
    let valid = || b["vaultEpoch"] == epoch.load(std::sync::atomic::Ordering::Acquire);
    let repo = req_str(b, "repoId")?;
    let name = req_str(b, "branch")?;
    let base = req_str(b, "base")?;
    let head = req_str(b, "head")?;
    if !branch(&name) || !branch(&base) || !super::super::pr_poll::valid_repo(&repo) || !oid(&head)
    {
        return Err(stale());
    }
    let url = format!("https://api.github.com/repos/{repo}");
    let request =
        |req: reqwest::RequestBuilder| req.bearer_auth(token).header("User-Agent", "taomni-fleet");
    let lookup = |branch: String| {
        let r = request(client.get(format!("{url}/git/ref/heads/{branch}")));
        async move {
            let res = r.send().await.map_err(|_| unknown())?;
            if res.status().as_u16() == 404 {
                return Ok(None);
            }
            let data = read(res).await?;
            if data["ref"] != format!("refs/heads/{branch}") {
                return Err(unknown());
            }
            Ok(Some(
                data.pointer("/object/sha")
                    .and_then(Value::as_str)
                    .filter(|s| oid(s))
                    .ok_or_else(unknown)?
                    .to_owned(),
            ))
        }
    };
    // All failures before a mutating request are safe to retry with a fresh preview.
    // After POST, lookup failures must keep the claim pending for reconciliation.
    let old = lookup(name.clone()).await.map_err(|_| unavailable())?;
    if !reconcile {
        let remote_base = lookup(base.clone()).await.map_err(|_| unavailable())?;
        if !remote_base.is_some_and(|oid| b["baseOid"] == oid) {
            return Err(stale());
        }
    }
    if b["step"] == "push" {
        if old.as_ref() != Some(&head) {
            if reconcile {
                return Err(unknown());
            }
            let parent = match old.as_ref() {
                Some(prev) => prev.clone(),
                None => req_str(b, "baseOid")?,
            };
            let root = req_str(b, "root")?;
            let target = head.clone();
            let bytes =
                tokio::task::spawn_blocking(move || pack(Path::new(&root), &parent, &target))
                    .await
                    .map_err(|_| unavailable())?
                    .map_err(|_| unavailable())?;
            let prior = old.unwrap_or_else(|| "0".repeat(40));
            let line = format!("{prior} {head} refs/heads/{name}\0report-status\n");
            let mut body = format!("{:04x}{line}0000", line.len() + 4).into_bytes();
            body.extend_from_slice(&bytes);
            if !valid() {
                return Err(unavailable());
            }
            let _ = client
                .post(format!("https://github.com/{repo}.git/git-receive-pack"))
                .header("User-Agent", "taomni-fleet")
                .header("Content-Type", "application/x-git-receive-pack-request")
                .header("Accept", "application/x-git-receive-pack-result")
                .basic_auth("x-access-token", Some(token))
                .body(body)
                .send()
                .await;
            if lookup(name.clone()).await?.as_ref() != Some(&head) {
                return Err(unknown());
            }
        }
        return Ok(json!({"step":"push","head":head}));
    }
    if old.as_ref() != Some(&head) {
        return Err(stale());
    }
    let pulls = format!("{url}/pulls");
    let filter = format!("{}:{name}", repo.split_once('/').ok_or_else(stale)?.0);
    let existing = read(
        request(client.get(&pulls))
            .query(&[("state", "open"), ("head", &filter), ("base", &base)])
            .send()
            .await
            .map_err(|_| unavailable())?,
    )
    .await
    .map_err(|_| unavailable())?;
    let rows = existing.as_array().ok_or_else(unavailable)?;
    if rows.len() > 1 || (!reconcile && !valid()) {
        return Err(unavailable());
    }
    let pr = if rows.is_empty() && !reconcile {
        read(
            request(client.post(&pulls))
                .json(&json!({"head":name,"base":base,"title":b["title"]}))
                .send()
                .await
                .map_err(|_| unknown())?,
        )
        .await?
    } else if rows.len() == 1 {
        rows[0].clone()
    } else {
        return Err(unknown());
    };
    if !reconcile && pr["base"]["sha"] != b["baseOid"]
        || pr["head"]["sha"] != head
        || pr["head"]["ref"] != name
        || pr["base"]["ref"] != base
        || pr["head"]["repo"]["full_name"] != repo
    {
        return Err(unknown());
    }
    let number = pr["number"].as_u64().ok_or_else(unknown)?;
    Ok(
        json!({"step":"create_pr","head":head,"number":number,"url":format!("https://github.com/{repo}/pull/{number}")}),
    )
}

#[test]
fn push_pack_contains_only_a_reviewed_single_commit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| Git::run_safe_git(root, args).unwrap();
    git(&["init", "-b", "main"]);
    git(&["config", "user.name", "Fixture"]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    git(&["commit", "--allow-empty", "-m", "initial"]);
    let initial = git(&["rev-parse", "HEAD"]);
    std::fs::write(root.join("a"), "new").unwrap();
    git(&["add", "a"]);
    git(&["commit", "-m", "feature"]);
    let head = git(&["rev-parse", "HEAD"]);
    assert!(pack(root, &initial, &head).unwrap().starts_with(b"PACK"));
    git(&["commit", "--allow-empty", "-m", "second"]);
    assert!(pack(root, &initial, &git(&["rev-parse", "HEAD"])).is_err());
}
