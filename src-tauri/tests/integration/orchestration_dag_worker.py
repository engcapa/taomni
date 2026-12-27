#!/usr/bin/env python3
import json, os, re, subprocess, sys, time

# Disposable fixture evidence follows the same transcript archival path as production.
history = ".codex/sessions" if "app-server" in sys.argv else ".claude/projects"
archive = os.path.join(os.environ["HOME"], history)
os.makedirs(archive, exist_ok=True)
LAUNCH_LOG = os.path.join(archive, "external_launches.log")
assert os.environ["HOME"] == "/home/worker"
assert "GITHUB_TOKEN" not in os.environ and "SSH_AUTH_SOCK" not in os.environ
with open(LAUNCH_LOG, "a") as lf:
    lf.write(os.environ.get("TAOMNI_TASK_ID", "unknown") + "\n")

def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

def run_cli(args):
    cli = os.environ["TAOMNI_CLI_BIN"]
    lease_file = os.environ["TAOMNI_LEASE_FILE"]
    with open(lease_file, "r") as lf:
        lease = lf.read()
    p = subprocess.run([cli, "orchestration", *args, "--lease-stdin", "--json"],
                       input=lease, text=True, capture_output=True)
    if p.returncode != 0:
        raise RuntimeError(f"cli {args} failed rc={p.returncode}: {p.stdout} {p.stderr}")
    return json.loads(p.stdout)

def current_rev(run_id, task_id):
    res = run_cli(["task-list", "--run-id", run_id])
    for t in res.get("result", {}).get("tasks", []):
        if t.get("id") == task_id:
            return str(t.get("revision", "1"))
    return "1"

def handle_prompt(prompt_text):
    m = re.search(r"TAIL_MARKER=([A-Z0-9_]+)", prompt_text)
    if not m:
        raise RuntimeError(f"tail marker missing from prompt: {prompt_text[:200]}")
    marker = m.group(1)
    if "PHASE: implement" in prompt_text:
        os.makedirs("src", exist_ok=True)
        with open("src/tail_feature.txt", "w") as fh:
            fh.write(marker + "\n")
    elif "PHASE: verify" in prompt_text:
        if not os.path.exists("src/tail_feature.txt"):
            raise RuntimeError("verify worktree missing upstream materialized src/tail_feature.txt!")
        actual = open("src/tail_feature.txt").read().strip()
        if actual != marker:
            raise RuntimeError(f"verify marker mismatch: {actual} != {marker}")

task_id = os.environ["TAOMNI_TASK_ID"]
dispatch_id = os.environ["TAOMNI_DISPATCH_ID"]
run_id = os.environ["TAOMNI_RUN_ID"]
sid = f"sid-r4-{dispatch_id}"

for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
    if msg.get("jsonrpc") == "2.0" and "method" in msg:
        method = msg["method"]
        req_id = msg.get("id")
        if method == "initialize":
            emit({"jsonrpc": "2.0", "id": req_id, "result": {"userAgent": "codex-r4"}})
        elif method == "thread/start":
            emit({"jsonrpc": "2.0", "id": req_id, "result": {"thread": {"id": sid}}})
        elif method == "turn/start":
            prompt_text = msg["params"]["input"][0]["text"]
            emit({"jsonrpc": "2.0", "id": req_id, "result": {"turn": {"id": "turn-r4-1"}}})
            handle_prompt(prompt_text)
            emit({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId":sid,"turn": {"id": "turn-r4-1", "status": "completed"}}})
            time.sleep(0.03)
            rev = current_rev(run_id, task_id)
            run_cli(["worker-done", "--task-id", task_id, "--dispatch-id", dispatch_id, "--revision", rev, "--outcome", "succeeded"])
            break
        continue
    if msg.get("type") != "user":
        continue
    prompt_text = msg.get("message", {}).get("content", "")
    emit({"type": "system", "subtype": "init", "session_id": sid, "tools": ["Write"]})
    handle_prompt(prompt_text)
    emit({"type": "result", "subtype": "success", "session_id": sid, "is_error": False, "usage": {"input_tokens": 40, "output_tokens": 15}})
    time.sleep(0.03)
    rev = current_rev(run_id, task_id)
    run_cli(["worker-done", "--task-id", task_id, "--dispatch-id", dispatch_id, "--revision", rev, "--outcome", "succeeded"])
    break
