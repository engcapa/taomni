use super::*;
use crate::orchestration::contract::{
    CreateRunParams, CreateTaskParams, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
};
use crate::orchestration::service::OrchestrationService;
use crate::orchestration::store::now_ms;
use std::{
    fs,
    io::{Cursor, Write},
    os::unix::fs::symlink,
};

const TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
const RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
fn word(body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
    )
}
fn package(doc: &str, rels: &str, extra: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [
        ("[Content_Types].xml", TYPES),
        ("_rels/.rels", rels),
        ("word/document.xml", doc),
    ]
    .into_iter()
    .chain(extra.iter().copied())
    {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
fn example() -> Vec<u8> {
    package(
        &word(
            r#"
      <w:p><w:r><w:t>actual &amp; exported</w:t></w:r><w:r><w:tab/><w:t>text &#x2713;</w:t></w:r></w:p>
      <w:p><w:r><w:rPr><w:vanish/></w:rPr><w:t>hidden</w:t></w:r></w:p>
      <w:p><w:hyperlink><w:r><w:t>not projected</w:t></w:r></w:hyperlink></w:p>
      <w:tbl><w:tr><w:tc><w:p><w:r><w:t>table excluded</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
      <w:p><w:r><w:t>second paragraph</w:t></w:r></w:p><w:sectPr/>
    "#,
        ),
        RELS,
        &[
            ("word/comments.xml", "not projected"),
            (
                "word/_rels/document.xml.rels",
                "external relationship ignored",
            ),
        ],
    )
}

#[test]
fn docx_projection_decodes_actual_text_and_rejects_untrusted_package_envelopes() {
    let parsed = super::super::docx_projection::project(example()).unwrap();
    assert_eq!(
        parsed.content,
        "actual & exported\ttext ✓\nsecond paragraph\n"
    );
    assert_eq!(parsed.paragraphs, 2);
    assert_eq!(parsed.omitted_paragraphs, 2);
    assert_eq!(parsed.omitted_body_blocks, 1);
    for bad in [
        package(
            "<!DOCTYPE doc [<!ENTITY x SYSTEM 'file:///tmp/secret'>]>",
            RELS,
            &[],
        ),
        package(
            &word("<w:p><w:r><w:t>&unknown;</w:t></w:r></w:p>"),
            RELS,
            &[],
        ),
        package(
            &word("<w:p/>"),
            &RELS.replace("word/document.xml", "https://example.invalid/file.xml"),
            &[],
        ),
        package(
            &word("<w:p/>"),
            RELS,
            &[("word/vbaProject.bin", "unsupported")],
        ),
        package(&word("<w:p/>"), RELS, &[("WORD/DOCUMENT.XML", "duplicate")]),
        package(&word("<w:p/>"), RELS, &[("../private", "traversal")]),
        package(
            &word(&format!(
                "<w:p><w:r><w:t>{}</w:t></w:r></w:p>",
                "x".repeat(128 * 1024 + 1)
            )),
            RELS,
            &[],
        ),
        package(
            &word(&format!(
                "{}{}",
                "<w:custom>".repeat(65),
                "</w:custom>".repeat(65)
            )),
            RELS,
            &[],
        ),
        vec![0; 32],
    ] {
        assert!(super::super::docx_projection::project(bad).is_err());
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    service: OrchestrationService,
    human: AuthenticatedPrincipal,
    worker: AuthenticatedPrincipal,
    run: String,
    task: String,
    dispatch: String,
}
impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("worktree");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("body.docx"), example()).unwrap();
        let service = OrchestrationService::open_in_memory("docx").unwrap();
        let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let (run,task,dispatch) = service.commit(|s| {
            let (run,_) = s.create_run("human", &CreateRunParams {project_id: root.to_string_lossy().into_owned(),base_ref:"main".into(),objective:"read document".into(),lead_agent:"Claude Code".into(), policy_ref:None},now_ms())?;
            let (task,_,_) = s.create_task(&CreateTaskParams {run_id:run.clone(),title:"read".into(),agent_id:"Claude Code".into(),parent_task_id:None,depends_on:vec![],spec:json!({}),requested_scope:vec!["worktree:read".into(),ACTION.into()],branch:None},now_ms())?;
            let claimed = s.claim_next(now_ms())?.unwrap();
            s.mark_dispatch_active(&claimed.dispatch_id,now_ms())?;
            s.conn.execute("INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at) VALUES('docx-wt',?1,?2,?3,?3,'taomni/read','0123456789abcdef0123456789abcdef01234567',?4,?5)",params![run,task,root.to_str().unwrap(),claimed.dispatch_id,now_ms()]).map_err(|e|store_err("docx fixture",e))?;
            Ok((run,task,claimed.dispatch_id))
        }).unwrap();
        let worker = AuthenticatedPrincipal {
            subject: "worker".into(),
            role: PrincipalRole::Worker,
            channel: "local-ipc".into(),
            device_id: None,
            run_id: Some(run.clone()),
            dispatch_id: Some(dispatch.clone()),
            epoch: Some(1),
            audience: "cli".into(),
            authenticated_at_ms: now_ms(),
        };
        Self {
            _dir: dir,
            root,
            service,
            human,
            worker,
            run,
            task,
            dispatch,
        }
    }
    fn call(
        &self,
        actor: &AuthenticatedPrincipal,
        id: &str,
        args: Value,
    ) -> crate::orchestration::contract::OrchestrationResponse {
        self.service.execute(
            actor,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                command: "domain.execute".into(),
                request_id: id.into(),
                params: args,
            },
        )
    }
    fn worker_args(path: &str) -> Value {
        json!({"action":ACTION,"path":path})
    }
    fn human_args(&self) -> Value {
        json!({"action":ACTION,"path":"body.docx","runId":self.run,"taskId":self.task,"dispatchId":self.dispatch})
    }
}

#[test]
fn docx_wire_requires_current_explicit_scope_owned_root_and_fresh_read() {
    let f = Fixture::new();
    let args = Fixture::worker_args("body.docx");
    let first = f.call(&f.worker, "read", args.clone());
    assert!(first.ok, "{first:?}");
    let result = first.result.unwrap();
    assert_eq!(
        result["content"],
        "actual & exported\ttext ✓\nsecond paragraph\n"
    );
    assert_eq!(
        result["sourceSha256"],
        hex::encode(Sha256::digest(example()))
    );
    assert!(
        !f.call(&f.worker, "read", args.clone()).ok,
        "document content must not replay"
    );
    assert!(f.call(&f.human, "person", f.human_args()).ok);
    assert!(!f.call(&f.human, "no-target", args.clone()).ok);
    assert!(
        !f.call(
            &f.worker,
            "wrong-target",
            json!({"action":ACTION,"path":"body.docx","dispatchId":"other"})
        )
        .ok
    );
    assert!(
        !f.call(
            &f.worker,
            "caller-root",
            json!({"action":ACTION,"path":"body.docx","worktreeRoot":f.root})
        )
        .ok
    );
    for path in [
        "../body.docx",
        ".hidden.docx",
        "/body.docx",
        "body.docm",
        "folder\\body.docx",
    ] {
        assert!(!f.call(&f.worker, path, Fixture::worker_args(path)).ok);
    }
    let outside = f._dir.path().join("outside.docx");
    fs::write(&outside, example()).unwrap();
    symlink(&outside, f.root.join("linked.docx")).unwrap();
    assert!(
        !f.call(&f.worker, "symlink", Fixture::worker_args("linked.docx"))
            .ok
    );
    fs::hard_link(&outside, f.root.join("hard.docx")).unwrap();
    assert!(
        !f.call(&f.worker, "hardlink", Fixture::worker_args("hard.docx"))
            .ok
    );
    let outside_dir = f._dir.path().join("outside-dir");
    fs::create_dir(&outside_dir).unwrap();
    fs::write(outside_dir.join("body.docx"), example()).unwrap();
    let held = f._dir.path().join("held");
    fs::rename(&f.root, &held).unwrap();
    symlink(&outside_dir, &f.root).unwrap();
    assert!(!f.call(&f.worker, "root-swapped", args.clone()).ok);
    fs::remove_file(&f.root).unwrap();
    fs::rename(&held, &f.root).unwrap();
    fs::write(f.root.join("secret.docx"),package(&word("<w:p><w:r><w:t>-----BEGIN PRIVATE </w:t></w:r><w:r><w:t>KEY-----</w:t></w:r></w:p>"),RELS,&[])).unwrap();
    assert_eq!(
        f.call(&f.worker, "secret", Fixture::worker_args("secret.docx"))
            .error
            .unwrap()
            .code,
        ErrorCode::OutputBlocked
    );
    f.service
        .commit(|s| {
            s.conn
                .execute(
                    "UPDATE grants SET actions_json='[\"worktree:read\"]' WHERE dispatch_id=?1",
                    [&f.dispatch],
                )
                .map_err(|e| store_err("narrow fixture", e))?;
            Ok(())
        })
        .unwrap();
    assert!(!f.call(&f.worker, "missing-scope", args.clone()).ok);
    assert!(
        !f.call(&f.human, "missing-selected-scope", f.human_args())
            .ok
    );
    f.service.commit(|s| {s.conn.execute("UPDATE grants SET actions_json='[\"worktree:read\",\"viewer.read_docx\"]' WHERE dispatch_id=?1",[&f.dispatch]).map_err(|e|store_err("restore fixture",e))?; s.conn.execute("UPDATE runs SET state='frozen' WHERE id=?1",[&f.run]).map_err(|e|store_err("freeze fixture",e))?; Ok(())}).unwrap();
    assert!(!f.call(&f.human, "frozen", f.human_args()).ok);
    assert!(!f.call(&f.worker, "frozen-worker", args.clone()).ok);
    f.service
        .commit(|s| {
            s.conn
                .execute("UPDATE runs SET state='active' WHERE id=?1", [&f.run])
                .map_err(|e| store_err("restore fixture", e))?;
            s.conn
                .execute(
                    "UPDATE grants SET revoked_at=?2 WHERE dispatch_id=?1",
                    params![f.dispatch, now_ms()],
                )
                .map_err(|e| store_err("revoke fixture", e))?;
            Ok(())
        })
        .unwrap();
    assert!(!f.call(&f.worker, "revoked", args).ok);
    assert!(!f.call(&f.human, "revoked-person", f.human_args()).ok);
}

#[test]
fn docx_release_rechecks_human_selected_attempt_after_result_was_generated() {
    let f = Fixture::new();
    let args = f.human_args();
    let result = f.call(&f.human, "read-for-release", args.clone()).result.unwrap();
    let worker_args = Fixture::worker_args("body.docx");
    let worker_result = f.call(&f.worker, "worker-for-release", worker_args.clone()).result.unwrap();
    let epoch = f.service.vault_epoch();
    f.service.commit(|store| {
        // Exercise the actual production release gate on a result generated
        // before this transaction; the selected attempt is not the Human's principal.
        verify_release(store,&f.human,&args,&result,epoch,now_ms())?;
        verify_release(store,&f.worker,&worker_args,&worker_result,epoch,now_ms())?;
        let mut wrong = result.clone();
        wrong["dispatchId"] = json!("another");
        assert!(verify_release(store,&f.human,&args,&wrong,epoch,now_ms()).is_err());
        store.conn.execute("UPDATE grants SET revoked_at=?2 WHERE dispatch_id=?1",
            params![f.dispatch,now_ms()]).map_err(|e|store_err("revoke result fixture",e))?;
        assert!(verify_release(store,&f.human,&args,&result,epoch,now_ms()).is_err());
        assert!(verify_release(store,&f.worker,&worker_args,&worker_result,epoch,now_ms()).is_err());
        Ok(())
    }).unwrap();
}
