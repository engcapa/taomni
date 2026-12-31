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
    runtime.block_on(run(false, false));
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
    runtime.block_on(run(true, false));
}

#[test]
#[ignore = "hosted Linux only, requires matching CLI, Python and unprivileged namespaces"]
fn orchestration_native_reviewed_responses_json_denial() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .on_thread_start(install_test_authority)
        .build()
        .unwrap();
    runtime.block_on(run(true, true));
}

async fn run(codex: bool, buffered: bool) {
    let script = if codex { RESPONSES_WORKER } else { WORKER };
    let cli = PathBuf::from(std::env::var_os("TAOMNI_QA_CLI").unwrap())
        .canonicalize()
        .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let worker = temp.path().canonicalize().unwrap().join("worker");
    fs::write(&worker, script).unwrap();
    fs::set_permissions(&worker, fs::Permissions::from_mode(0o700)).unwrap();
    let mut config = if buffered {
        buffered_tests::config()
    } else if codex {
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
        assert_eq!(request["responseStream"], !buffered);
        let body: Value = serde_json::from_str(request["body"].as_str().unwrap()).unwrap();
        assert_eq!(body["stream"], !buffered);
        assert_eq!(body["store"], false);
        if buffered {
            assert_eq!(request["codexTransport"], "bufferedJson");
            assert_eq!(request["ceiling"]["requests"], 1);
        } else {
            assert!(request.get("codexTransport").is_none());
        }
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

#[test]
#[ignore = "hosted Linux only, requires the paired CLI and unprivileged namespaces"]
fn orchestration_native_reviewed_gemini_denial() {
    reject_owner(ReviewCase::Gemini);
}

#[test]
#[ignore = "hosted Linux only, requires the paired CLI and unprivileged namespaces"]
fn orchestration_native_reviewed_gemini_stream_denial() {
    reject_owner(ReviewCase::GeminiStream);
}

#[test]
#[ignore = "hosted Linux only, requires the paired CLI and unprivileged namespaces"]
fn orchestration_native_reviewed_gemini_context_denial() {
    reject_owner(ReviewCase::GeminiDialog);
}

#[test]
#[ignore = "hosted Linux only, requires the paired CLI and unprivileged namespaces"]
fn orchestration_native_withdrawn_gemini_dialog_denial() {
    reject_owner(ReviewCase::Withdrawn);
}

#[test]
#[ignore = "hosted Linux only, requires the paired CLI and unprivileged namespaces"]
fn orchestration_native_reviewed_deepseek_denial() {
    reject_owner(ReviewCase::DeepSeek);
}

#[test]
#[ignore = "hosted Linux only, requires the paired CLI and unprivileged namespaces"]
fn orchestration_native_reviewed_deepseek_stream_denial() {
    reject_owner(ReviewCase::DeepSeekStream);
}

#[derive(Clone, Copy, PartialEq)]
enum ReviewCase {
    Gemini,
    GeminiStream,
    GeminiDialog,
    Withdrawn,
    DeepSeek,
    DeepSeekStream,
}

fn reject_owner(case: ReviewCase) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .on_thread_start(install_test_authority)
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(60), deny_owner(case))
                .await
                .unwrap()
        });
}

async fn deny_owner(case: ReviewCase) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let cli = PathBuf::from(std::env::var_os("TAOMNI_QA_CLI").unwrap())
        .canonicalize()
        .unwrap();
    let deepseek = matches!(case, ReviewCase::DeepSeek | ReviewCase::DeepSeekStream);
    let stream = matches!(case, ReviewCase::GeminiStream | ReviewCase::DeepSeekStream);
    let dialog = matches!(case, ReviewCase::GeminiDialog | ReviewCase::Withdrawn);
    let withdrawn = case == ReviewCase::Withdrawn;
    let (mut spec, provider, agent, peer) = if deepseek {
        (
            super::deepseek_owner::config(),
            "deepseek",
            "DeepSeek API",
            "taomni-deepseek",
        )
    } else {
        (
            super::gemini::config(),
            "google-gemini",
            "ACP · Gemini",
            "taomni-gemini",
        )
    };
    if deepseek && stream {
        spec["protocol"] = json!("taomni.deepseek.chat.stream.v1");
    } else if stream {
        spec["protocol"] = json!("taomni.gemini.stream.v1");
    }
    if dialog {
        spec["protocol"] = json!("taomni.gemini.dialog.v1");
    }
    let hash = contract::fingerprint(&cli).unwrap();
    spec["cliSha256"] = json!(hash);
    spec["workerSha256"] = json!(hash);
    let (mut f, initial) = fixture_for(&cli, Some(&cli), spec).await;
    let (plan, prompt, prior) = if withdrawn {
        let (next, question, text) =
            super::gemini::dialog_tests::question_only_tests::hosted(&mut f, &cli).await;
        (Some(next), question, Some(text))
    } else if dialog {
        let (next, question, text) = super::gemini::dialog_tests::hosted(&mut f, &cli).await;
        (Some(next), question, Some(text))
    } else {
        (initial, "review", None)
    };
    let state = &f.state;
    let guard = launch_admission::scope(f.owner.clone(), state.epoch, async {
        plan.as_ref()
            .unwrap()
            .start(&state.dispatch, &state.run, &state.task, &state.lease)
    })
    .await
    .unwrap();
    let dir = guard.dir.path().to_owned();
    let mut cmd = Command::new(linux_sandbox::BWRAP);
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin")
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
            "--setenv",
            "TAOMNI_WORKTREE_READ_ONLY",
            "1",
            "--setenv",
            "TAOMNI_AGENT_ID",
            agent,
            "--chdir",
            "/home/worker",
        ]);
    plan.unwrap().attach(&mut cmd, &guard);
    let mut child = cmd
        .arg("--acp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let frame = |id: u64, name: &str, params: Value| {
        format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":id,"method":name,"params":params})
        )
    };
    input
        .write_all(
            frame(
                1,
                "initialize",
                json!({"clientCapabilities":{},"protocolVersion":1,
        "clientInfo":{"name":"taomni-orch","version":env!("CARGO_PKG_VERSION")}}),
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let init: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(init["id"], 1);
    assert_eq!(init["result"]["agentInfo"]["name"], peer);
    input
        .write_all(
            frame(
                2,
                "session/new",
                json!({"cwd":"/home/worker","mcpServers":[]}),
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let new: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(new["id"], 2);
    let sid = new["result"]["sessionId"].as_str().unwrap();
    super::gemini::connect(&f, sid);
    input
        .write_all(
            frame(
                3,
                "session/prompt",
                json!({"sessionId":sid,"prompt":[{"type":"text","text":prompt}]}),
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let view = loop {
        assert!(child.try_wait().unwrap().is_none());
        let v = f.call("main", Value::Null).unwrap();
        if v["status"] == "pending" {
            break v;
        }
        assert_eq!(v["status"], "idle");
        tokio::time::sleep(Duration::from_millis(40)).await;
    };
    assert_eq!(view["provider"], provider);
    assert_eq!(view["endpoint"], state.manifest.endpoint());
    assert_eq!(view["responseStream"], stream);
    assert_eq!(view["verifiedBytes"], 0);
    assert_eq!(
        state
            .manifest
            .endpoint()
            .ends_with(":streamGenerateContent?alt=sse"),
        stream && !deepseek
    );
    assert!(!view.to_string().contains(sid));
    let body: Value = serde_json::from_str(view["body"].as_str().unwrap()).unwrap();
    if deepseek {
        assert_eq!(
            view["endpoint"],
            "https://api.deepseek.com/chat/completions"
        );
        assert_eq!(view["ceiling"]["requests"], 1);
        assert!(view.get("contextReview").is_none());
        let mut expected = json!({"model":"deepseek-flash","max_tokens":256,"stream":stream,
              "thinking":{"type":"disabled"},"messages":[{"role":"user","content":"review"}]});
        if stream {
            expected["stream_options"] = json!({"include_usage":true});
        }
        assert_eq!(body, expected);
    } else if withdrawn {
        assert!(view.get("contextReview").is_none());
        assert!(!view.to_string().contains(prior.unwrap()));
        assert_eq!(
            body,
            json!({"contents":[{"role":"user","parts":[{"text":prompt}]}],
              "generationConfig":{"candidateCount":1,"maxOutputTokens":256,"responseMimeType":"text/plain"}})
        );
    } else if let Some(text) = prior {
        assert!(view["contextReview"].is_string());
        assert_eq!(
            body,
            json!({"contents":[
            {"role":"user","parts":[{"text":"review"}]},
            {"role":"model","parts":[{"text":text}]},
            {"role":"user","parts":[{"text":prompt}]}
        ],"generationConfig":{"candidateCount":1,"maxOutputTokens":256,"responseMimeType":"text/plain"}})
        );
    } else {
        assert_eq!(
            body,
            json!({"contents":[{"role":"user","parts":[{"text":"review"}]}],
        "generationConfig":{"candidateCount":1,"maxOutputTokens":256,"responseMimeType":"text/plain"}})
        );
    }
    let deny = json!({"operationId":view["operationId"],"review":view["review"],"allow":false});
    assert!(f.call("detached", deny.clone()).is_err());
    assert_eq!(f.call("main", deny).unwrap()["status"], "cancelRequested");
    let result: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(
        result,
        json!({"jsonrpc":"2.0","id":3,"result":{"stopReason":"error"}})
    );
    assert!(lines.next_line().await.unwrap().is_none());
    let exit = child.wait_with_output().await.unwrap();
    assert_eq!(exit.status.code(), Some(5));
    assert!(exit.stderr.is_empty());
    drop(guard);
    assert!(!dir.exists());
    assert_eq!(f.call("main", Value::Null).unwrap()["status"], "idle");
    let s = f.owner.store_guard().unwrap();
    let deepseek_usage: u32 = s
        .conn
        .query_row("SELECT count(*) FROM deepseek_response_usage", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(deepseek_usage, 0);
    for table in ["effects", "gemini_response_usage"] {
        assert_eq!(
            s.conn
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                    .get::<_, u32>(0))
                .unwrap(),
            u32::from(dialog)
        );
        assert_eq!(
            s.conn
                .query_row(
                    &format!("SELECT count(*) FROM {table} WHERE dispatch_id=?1"),
                    [&state.dispatch],
                    |r| r.get::<_, u32>(0)
                )
                .unwrap(),
            0
        );
    }
}
