//! Hosted-only proof of the real bwrap/CLI/Unix-socket boundary. The
//! disposable worker never receives a key and the operator always refuses.
use super::*;
use crate::orchestration::linux_sandbox;
use std::{fs, process::Stdio};

const WORKER: &str = r#"#!/usr/bin/python3
import http.client, json, os, sys, urllib.parse

assert os.environ["HOME"] == "/home/worker"
assert not os.path.exists("/home/worker/.claude/.credentials.json")
assert os.environ["ANTHROPIC_AUTH_TOKEN"] == "taomni-local"
assert "ANTHROPIC_API_KEY" not in os.environ
assert os.environ["CLAUDE_CODE_MAX_OUTPUT_TOKENS"] == "256"
assert sys.argv[1:] == ["--print", "--model", "claude-example-1", "--strict-mcp-config",
                       "--disable-slash-commands", "--tools", "Read,Glob,Grep"]
endpoint = urllib.parse.urlsplit(os.environ["ANTHROPIC_BASE_URL"])
assert endpoint.hostname == "127.0.0.1" and endpoint.scheme == "http"
assert [x.split(':')[0].strip() for x in open('/proc/net/dev').readlines()[2:]] == ["lo"]
headers = {"content-type":"application/json","anthropic-version":"2023-06-01",
           "authorization":"Bearer local-only"}
payload = json.dumps({"model":"claude-example-1","max_tokens":64,
                      "messages":[{"role":"user","content":"hosted denial"}]})
for target in ("/v1/files", "/v1/messages?beta=true"):
    conn = http.client.HTTPConnection(endpoint.hostname, endpoint.port, timeout=20)
    conn.request("POST", target, payload, headers)
    response = conn.getresponse()
    assert response.status == 403, response.status
    assert json.loads(response.read())["error"]["type"] == "permission_error"
    conn.close()
print("denied-both")
"#;

#[test]
#[ignore = "hosted Linux only, requires matching CLI, Python and unprivileged namespaces"]
fn orchestration_native_reviewed_model_denial() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .on_thread_start(install_test_authority)
        .build()
        .unwrap();
    runtime.block_on(run(false));
}

const RESPONSES_WORKER: &str = r#"#!/usr/bin/python3
import http.client, json, os, sys, re
assert os.environ["HOME"]=="/home/worker"
assert os.environ["CODEX_HOME"]=="/home/worker/.codex"
assert not os.path.exists("/home/worker/.codex/auth.json")
assert os.environ["TAOMNI_MODEL_PLACEHOLDER"]=="taomni-local"
assert "OPENAI_API_KEY" not in os.environ
assert "ANTHROPIC_API_KEY" not in os.environ
assert sys.argv[-3:]==["app-server","--listen","stdio://"]
assert sys.argv[1:-3:2]==["-c"]*len(sys.argv[2:-3:2])
assert 'model_provider="taomni"' in sys.argv
assert 'model="gpt-example"' in sys.argv
config=sys.argv[2]
assert 'supports_websockets=false' in config and 'request_max_retries=0' in config
port=int(re.search(r'base_url="http://127[.]0[.]0[.]1:(\d+)/v1"',config).group(1))
assert [x.split(':')[0].strip() for x in open('/proc/net/dev').readlines()[2:]] == ["lo"]
payload=json.dumps({"model":"gpt-example","store":False,"stream":True,
 "input":[{"type":"message","role":"user","content":[{"type":"input_text","text":"hosted denial"}]}],
 "client_metadata":{"value":"local-only"},"tools":[{"type":"function","name":"local-only"}]})
for target in ("/v1/messages", "/v1/responses"):
    conn=http.client.HTTPConnection("127.0.0.1",port,timeout=20)
    conn.request("POST",target,payload,{"content-type":"application/json","authorization":"Bearer local-only"})
    response=conn.getresponse()
    assert response.status == 403, response.status
    assert json.loads(response.read())["error"]["type"]=="permission_error"
    conn.close()
print("denied-both")
"#;

#[test]
#[ignore = "hosted Linux only, requires matching CLI, Python and unprivileged namespaces"]
fn orchestration_native_reviewed_responses_denial() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .on_thread_start(install_test_authority)
        .build()
        .unwrap();
    runtime.block_on(run(true));
}

async fn run(codex: bool) {
    let script = if codex { RESPONSES_WORKER } else { WORKER };
    let cli = PathBuf::from(std::env::var_os("TAOMNI_QA_CLI").unwrap())
        .canonicalize()
        .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let worker = temp.path().canonicalize().unwrap().join("worker");
    fs::write(&worker, script).unwrap();
    fs::set_permissions(&worker, fs::Permissions::from_mode(0o700)).unwrap();
    let mut config = if codex {
        responses_tests::config()
    } else {
        document()
    };
    config["cliSha256"] = json!(contract::digest(&fs::read(&cli).unwrap()));
    config["workerSha256"] = json!(contract::digest(script.as_bytes()));
    let (f, prepared) = fixture_for(&worker, Some(&cli), config).await;
    let plan = prepared.unwrap();
    let state = &f.state;
    let guard = launch_admission::scope(f.owner.clone(), state.epoch, async {
        plan.start(&state.dispatch, &state.run, &state.task, &state.lease)
    })
    .await
    .unwrap();
    let dir = guard.dir.path().to_owned();
    let mut cmd = Command::new(linux_sandbox::BWRAP);
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("ANTHROPIC_API_KEY", "must-be-removed")
        .env("OPENAI_API_KEY", "must-be-removed")
        .args(linux_sandbox::base_args())
        .arg("--ro-bind")
        .arg(&cli)
        .arg(&cli)
        .args([
            "--dir",
            "/home/worker",
            "--setenv",
            "HOME",
            "/home/worker",
            "--chdir",
            "/home/worker",
        ]);
    plan.attach(&mut cmd, &guard);
    if codex {
        cmd.args(["app-server", "--listen", "stdio://"]);
    } else {
        cmd.arg("--print");
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let request = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            assert!(
                child.try_wait().unwrap().is_none(),
                "bridge exited without approval"
            );
            let view = f.call("main", Value::Null).unwrap();
            if view["status"] == "pending" {
                break view;
            }
            assert_eq!(view["status"], "idle");
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .expect("no pending model request");
    assert!(request["body"].as_str().unwrap().contains("hosted denial"));
    assert!(!request.to_string().contains("local-only"));
    if codex {
        assert_eq!(request["provider"], "codex");
        assert_eq!(request["endpoint"], "https://api.openai.com/v1/responses");
    }
    let decline =
        json!({"operationId":request["operationId"],"review":request["review"],"allow":false});
    assert!(f.call("detached", decline.clone()).is_err());
    assert_eq!(
        f.call("main", decline).unwrap()["status"],
        "cancelRequested"
    );
    let result = tokio::time::timeout(Duration::from_secs(10), child.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert!(result.status.success());
    assert_eq!(result.stdout, b"denied-both\n");
    drop(guard);
    assert!(!dir.exists());
    assert_eq!(f.call("main", Value::Null).unwrap()["status"], "idle");
    let store = f.owner.store_guard().unwrap();
    let count: i64 = store
        .conn
        .query_row(
            "SELECT count(*) FROM effects WHERE kind='model.request'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
}
