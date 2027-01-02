//! Bounded, comparison-only evidence after a rejected host token. The
//! independent read cannot authorize a launch, change a token or emit a SID.
use super::*;
use crate::pages::contexts::directory;
use std::{fs, sync::Once};

fn reasons() -> Result<Vec<&'static str>, &'static str> {
    // SAFETY: the current process pseudo-handle remains valid in this caller.
    let handle = token(unsafe { GetCurrentProcess() }, TOKEN_QUERY).map_err(|_| "query-handle")?;
    let user = info(&handle, TokenUser).map_err(|_| "query-user")?;
    let account = sid_text(user[0] as PSID).map_err(|_| "query-account")?;
    let label = info(&handle, TokenIntegrityLevel).map_err(|_| "query-label")?;
    let integrity = sid_text(label[0] as PSID).map_err(|_| "query-integrity")?;
    let elevated = info(&handle, TokenElevation).map_err(|_| "query-elevation")?[0] != 0;
    let stats = info(&handle, TokenStatistics).map_err(|_| "query-statistics")?;
    // SAFETY: the returned structure is aligned, initialized, and retained
    // until the final use. Only a zero/nonzero check leaves this function.
    let login = unsafe { &*stats.as_ptr().cast::<TOKEN_STATISTICS>() }.AuthenticationId;
    let mut reasons = vec![];
    match (integrity.as_str(), elevated) {
        ("S-1-16-8192", false) | ("S-1-16-12288", true) => {}
        ("S-1-16-8192", true) => reasons.push("elevated-medium"),
        ("S-1-16-12288", false) => reasons.push("unelevated-high"),
        _ => reasons.push("other-integrity"),
    }
    if info(&handle, TokenSessionId).map_err(|_| "query-session")?[0] as u32 == 0 {
        reasons.push("noninteractive");
    }
    if login.HighPart == 0 && login.LowPart == 0 {
        reasons.push("no-logon");
    }
    if matches!(account.as_str(), "S-1-5-18" | "S-1-5-19" | "S-1-5-20") {
        reasons.push("service");
    }
    if info(&handle, TokenIsAppContainer).map_err(|_| "query-container")?[0] != 0 {
        reasons.push("container");
    }
    if info(&handle, TokenUIAccess).map_err(|_| "query-ui-access")?[0] != 0 {
        reasons.push("ui-access");
    }
    // SAFETY: handle remains open for this read-only token query.
    if unsafe { IsTokenRestricted(handle.as_raw_handle()) } != 0 {
        reasons.push("restricted");
    }
    if reasons.is_empty() {
        reasons.push("not-reproduced");
    }
    Ok(reasons)
}

fn publish(install: &Path) -> io::Result<()> {
    let Some(module) = install.parent().and_then(Path::parent) else {
        return Ok(());
    };
    if !module.ends_with("com.taomni.app.qa/plugins/tao-browser") {
        return Ok(());
    }
    let dir = directory(&module.join("data"), ".qa-browser-token")?;
    if fs::read_dir(&dir)?.take(256).count() == 256 {
        return Ok(());
    }
    let codes = reasons().unwrap_or_else(|kind| vec![kind]);
    let mut file = tempfile::NamedTempFile::new_in(&dir)?;
    serde_json::to_writer(
        file.as_file_mut(),
        &serde_json::json!({"schema": 1, "reasons": codes}),
    )
    .map_err(io::Error::other)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(dir.join(format!("{}.json", uuid::Uuid::new_v4())))?;
    Ok(())
}

pub(in crate::pages::windows::installed) fn refused(install: &Path) {
    static FIRST: Once = Once::new();
    FIRST.call_once(|| {
        let _ = publish(install);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn denial_evidence_has_no_identifier_or_free_text_and_is_qa_scoped() {
        assert!(reasons().is_ok());
        let temp = tempfile::tempdir().unwrap();
        for (name, expected) in [("com.taomni.app", false), ("com.taomni.app.qa", true)] {
            let module = temp.path().join(name).join("plugins/tao-browser");
            fs::create_dir_all(module.join("data")).unwrap();
            publish(&module.join("versions/0.2.0")).unwrap();
            let out = module.join("data/.qa-browser-token");
            assert_eq!(out.exists(), expected);
            if expected {
                let file = fs::read_dir(out).unwrap().next().unwrap().unwrap().path();
                let text = fs::read_to_string(file).unwrap();
                assert!(!text.contains("S-1-") && !text.contains('\\'));
                let row: serde_json::Value = serde_json::from_str(&text).unwrap();
                assert_eq!(row["schema"], 1);
                assert_eq!(row.as_object().unwrap().len(), 2);
                assert!((1..=7).contains(&row["reasons"].as_array().unwrap().len()));
            }
        }
    }
}
