//! Hosted-only operating-system boundary, separate from the memory endpoint
//! used by local units. No real preset, credentials or external endpoints.
use super::*;
use crate::orchestration::model_gateway::fingerprint;
use std::{fs, os::unix::fs::PermissionsExt};
const WORKER: &str = r#"#!/usr/bin/python3
import os, sys
assert all(os.isatty(i) for i in (0,1,2))
assert os.tcgetpgrp(0) == os.getpgrp()
assert len({(os.fstat(i).st_dev, os.fstat(i).st_ino, os.fstat(i).st_rdev) for i in (0,1,2)}) == 1
for image in ("/run/taomni/check", "/run/taomni/provider"):
    assert (os.stat(image).st_mode & 0o7777) == 0o500
    assert os.statvfs(image).f_flag & os.ST_RDONLY
    assert not os.access(image, os.W_OK)
for entry in os.listdir("/proc/self/fd"):
    try:
        target=os.readlink("/proc/self/fd/"+entry)
    except FileNotFoundError:
        continue
    assert "offline-program" not in target

assert os.environ["HOME"] == "/home/worker"
assert not any(key.startswith("TAOMNI_") for key in os.environ)
assert not os.path.exists("/run/taomni/model.sock")
assert [x.split(":")[0].strip() for x in open("/proc/net/dev").readlines()[2:]] == ["lo"]
assert open("sample").read()=="public"
try:
    open("write-me","w").close()
    raise RuntimeError("writable workspace")
except PermissionError: pass
except OSError as e:
    import errno
    assert e.errno==errno.EROFS
sys.stdout.buffer.write(b"\x1b]133;D;0\x07\x1b]52;ignored\x1b\\")
sys.stdout.write("older-public-marker\n" + "filtered text\n" * 1500)
sys.stdout.write("loading\r\x1b[K\x1b[?1049h\x1b[2;4H\x1b[?25l")
print("ready-for-owner", flush=True)
line=sys.stdin.readline()
assert line=="Explain the public example\n"
print("reviewed-input-received", flush=True)
second=sys.stdin.readline()
assert second=="Summarize the example again\n"
sys.stdout.write("\x1b[?1049l\x1b[?25h")
print("follow-up-received",flush=True)
"#;

#[test]
#[ignore = "Requires disposable Linux runner, devpts, user namespaces and paired CLI"]
fn orchestration_native_pty_dispatch_reads_reviews_and_exits_without_host_lease() {
    let built = PathBuf::from(std::env::var_os("TAOMNI_QA_CLI").unwrap())
        .canonicalize()
        .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    // Cargo can hard-link target/debug to deps. Exercise a private install
    // with the exact bytes of this job’s companion, never an alternate CLI.
    let original = fingerprint(&built).unwrap();
    let cli = tmp.path().canonicalize().unwrap().join("taomni-cli");
    fs::copy(&built, &cli).unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(fingerprint(&cli).unwrap(), original);
    assert_eq!(fingerprint(&built).unwrap(), original);
    let program = tmp.path().canonicalize().unwrap().join("fixture");
    fs::write(&program, WORKER).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let configured = json!([{"id":"aider","version":"fixture","maxInputs":2,"captureBytes":65536,"executable":program,
        "cliSha256":fingerprint(&cli).unwrap(),"workerSha256":fingerprint(&program).unwrap()}]);
    let _catalog = Catalog::use_config(configured.clone());
    check_before_dispatch(&program, &cli);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .on_thread_start(move || {
            pty_catalog::FIXTURE.with(|slot| slot.replace(Some(configured.to_string())));
        })
        .build()
        .unwrap();
    runtime.block_on(async{
        let home=tempfile::tempdir().unwrap();
        let profile=home.path().canonicalize().unwrap();
        let root=profile.join("worktrees/sample");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("sample"),"public").unwrap();
        let (owner,claim,lease)=planned(&profile,Some(20));
        let vars=vec![
            ("TAOMNI_MANAGED_PROVIDER".into(),"1".into()),
            ("TAOMNI_TASK_ID".into(),claim.task_id.clone()),
            ("TAOMNI_AGENT_ID".into(),AGENT.into()),
            ("TAOMNI_DISPATCH_ID".into(),claim.dispatch_id.clone()),
            ("TAOMNI_RUN_ID".into(),claim.run_id.clone()),
            ("TAOMNI_PROFILE_DIR".into(),profile.to_string_lossy().into_owned()),
            ("TAOMNI_LEASE_FILE".into(),lease.to_string_lossy().into_owned()),
            ("TAOMNI_CLI_BIN".into(),cli.to_string_lossy().into_owned()),
        ];
        let (actor,_rx)=launch_admission::scope(owner.clone(),owner.vault_epoch(),async{
            Actor::start(&claim,AGENT,&root,&profile,&vars).await
        }).await.unwrap();
        let call=|answer:Value|execute(&owner,"main",owner.vault_epoch(),serde_json::from_value(
            json!({"generation":"g","taskId":claim.task_id,"dispatchId":claim.dispatch_id,"answer":answer})
        ).unwrap());
        let read=|phase:&'static str|async move{
            tokio::time::timeout(Duration::from_secs(10),async{
                loop{
                    let view=call(Value::Null).unwrap();
                    if view["status"]=="exited" || (phase=="ready" && view["text"].as_str().unwrap().contains("ready-for-owner"))
                        || (phase=="again" && view["text"].as_str().unwrap().contains("reviewed-input-received")){break view;}
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }).await.unwrap()
        };
        let view=read("ready").await;
        assert_eq!(view["status"],"waiting");
        assert_eq!(view["hints"],2);
        assert_eq!(view["shellHint"],json!({"phase":"commandEnd","ordinal":1}));
        assert!(view["exitCode"].is_null());
        assert_eq!(view["canAccept"],false);
        assert_eq!(view["viewport"]["alternate"],true);
        assert_eq!(view["viewport"]["cursorVisible"],false);
        assert_eq!(view["viewport"]["rows"][1],"   ready-for-owner");
        assert!(!view["viewport"].to_string().contains("loading"));
        assert!(!view["text"].as_str().unwrap().contains("older-public-marker"));
        let capture=|action:Value|execute(&owner,"main",owner.vault_epoch(),serde_json::from_value(json!({
            "generation":"g","taskId":claim.task_id,"dispatchId":claim.dispatch_id,"capture":action
        })).unwrap());
        let page=capture(json!({"kind":"open","review":view["review"],"query":"older-public-marker"})).unwrap();
        assert_eq!(page["matches"],1);
        assert!(page["text"].as_str().unwrap().contains("older-public-marker"));
        assert!(!page.to_string().contains("ignored"));
        assert!(call(decide(&view,"send")).is_err());
        let closer=json!({"kind":"close","cursor":page["cursor"]});
        assert_eq!(capture(closer.clone()).unwrap()["status"],"closed");
        assert!(capture(closer).is_err());
        let refreshed=call(Value::Null).unwrap();
        assert_eq!(refreshed["viewport"],view["viewport"]);
        assert!(call(decide(&view,"send")).is_err());
        let view=refreshed;
        assert!(!view.to_string().contains("ignored"));
        let answer=decide(&view,"send");
        assert_eq!(call(answer.clone()).unwrap()["status"],"written");
        assert!(call(answer).is_err());
        let follow=read("again").await;
        assert_eq!(follow["canPropose"],true);
        assert_eq!(follow["canSend"],false);
        let next=execute(&owner,"main",owner.vault_epoch(),serde_json::from_value(json!({
            "generation":"g","taskId":claim.task_id,"dispatchId":claim.dispatch_id,
            "propose":{"review":follow["review"],"prompt":"Summarize the example again"}
        })).unwrap()).unwrap();
        assert_eq!(next["canSend"],true);
        assert_eq!(next["writtenCount"],1);
        let submit=decide(&next,"send");
        assert_eq!(call(submit.clone()).unwrap()["ordinal"],2);
        assert!(call(submit).is_err());
        let done=read("exited").await;
        assert_eq!(done["writtenCount"],2);
        assert!(done["text"].as_str().unwrap().contains("follow-up-received"));
        assert_eq!(done["exitCode"],0);
        assert_eq!(done["viewport"]["alternate"],false);
        assert_eq!(done["viewport"]["cursorVisible"],true);
        assert!(done["viewport"].to_string().contains("follow-up-received"));
        assert!(!done["viewport"].to_string().contains("ready-for-owner"));
        assert!(done["text"].as_str().unwrap().contains("reviewed-input-received"));
        assert!(!root.join("write-me").exists());
        assert_eq!(call(decide(&done,"accept")).unwrap()["status"],"reportAccepted");
        let proof=actor.stop().await;
        assert!(proof.confirmed_exited);
        assert_eq!(proof.exit_code,Some(0));
        // Interrupt after the human report and before supervisor settlement.
        // A newly opened writer must not relaunch, settle or replay a line.
        drop(actor);
        let old=Arc::downgrade(&owner);
        drop(owner);
        tokio::time::timeout(Duration::from_secs(3),async {
            while old.upgrade().is_some(){
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }).await.unwrap();
        let reopened=OrchestrationService::open_persistent(&profile,"g").unwrap();
        let store=reopened.store_guard().unwrap();
        assert_eq!(store.active_slot_count().unwrap(),0);
        let tasks=store.build_snapshot_for_window("reopen".into(),"main",true).unwrap().tasks;
        assert_eq!(tasks[0]["state"],"failed");
        assert_eq!(tasks[0]["dispatchState"],"fenced");
        let notice=&tasks[0]["ptyInterruptedExit"];
        assert_eq!(notice["exitCode"],0);
        assert_eq!(notice["report"],"accepted");
        assert_eq!(notice["writtenCount"],2);
        assert_eq!(notice["bytes"],done["bytes"]);
        assert!(!notice.to_string().contains("follow-up-received"));
        assert_eq!(store.conn.query_row("SELECT COUNT(*) FROM effects WHERE kind='pty.input'",[],
            |r|r.get::<_,i64>(0)).unwrap(),2);
        assert!(!root.join("write-me").exists());
    });
}

fn check_before_dispatch(program: &Path, cli: &Path) {
    use crate::orchestration::{OrchestrationClient, supervisor::SupervisorConfig};
    let tmp = tempfile::tempdir().unwrap();
    let profile = tmp.path().canonicalize().unwrap();
    let owner = Arc::new(OrchestrationService::open_persistent(&profile, "g").unwrap());
    let client = OrchestrationClient::new(owner.clone());
    client.configure_supervisor(
        SupervisorConfig {
            claude_binary: String::new(),
            cli_binary: Some(cli.to_owned()),
            worktree_base_dir: profile.join("worktrees"),
            default_repo_root: None,
            proxy_url: None,
        },
        None,
        None,
    );
    let sub = owner.subscribe("main").unwrap().subscription_id;
    let peer = pty_catalog::target(AGENT).unwrap().binding();
    let verify = || {
        crate::orchestration::managed_pty::decide(
            &client,
            "main",
            owner.vault_epoch(),
            serde_json::from_value(json!({
                "generation":"g","subscriptionId":sub,"verifyProgram":{
                    "id":"aider","peerRef":peer,"version":"fixture"
                }
            }))
            .unwrap(),
        )
    };
    assert!(verify().is_err());
    client.start_background_loops().unwrap();
    let status = verify().unwrap();
    assert_eq!(status["status"], "matched");
    assert!(!status.to_string().contains(profile.to_str().unwrap()));
    assert!(owner.pty_sessions.active.lock().unwrap().is_empty());
    let alias = program.with_extension("alias");
    fs::hard_link(program, &alias).unwrap();
    assert_eq!(verify().unwrap()["status"], "workerMismatch");
    fs::remove_file(alias).unwrap();
    fs::write(program, b"untrusted").unwrap();
    assert_eq!(verify().unwrap()["status"], "workerMismatch");
    fs::write(program, WORKER).unwrap();
    assert_eq!(verify().unwrap()["status"], "matched");
    client.stop_background_loops();
    assert!(verify().is_err());
}
