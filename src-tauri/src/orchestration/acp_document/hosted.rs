use super::*;

pub(in crate::orchestration) fn hosted_preview(
    owner: &OrchestrationService,
    run: &str,
    task: &str,
    pin: &Pin,
    path: PathBuf,
) -> Result<Value> {
    let request = Request {
        generation: owner.generation().into(),
        run_id: run.into(),
        task_id: task.into(),
        peer_ref: pin.binding(),
        dismiss: None,
    };
    if pin.workspace_snapshot() {
        let sibling = path.with_file_name("second-source-qa.rs");
        let view = preview_files(owner, "main", request, pin.clone(), |_| {
            Ok(Some(vec![path, sibling]))
        })?;
        let entries = view["entries"].as_array().unwrap();
        assert_eq!(entries[0]["text"], "public QA text 文字");
        assert_eq!(entries[1]["text"], "pub const QA: i32 = 7;");
        let confirmed: Vec<_> = entries
            .iter()
            .map(|entry| {
                json!({"ordinal":entry["ordinal"],"digest":entry["digest"],"confirmed":true})
            })
            .collect();
        return Ok(json!({
            "confirmed":true,"review":view["review"],"digest":view["digest"],"entries":confirmed
        }));
    }
    let receipt = preview(owner, "main", request, pin.clone(), |_| Ok(Some(path)))?;
    assert_eq!(receipt["text"], "public QA text 文字");
    Ok(json!({"confirmed":true,"digest":receipt["digest"],"review":receipt["review"]}))
}
