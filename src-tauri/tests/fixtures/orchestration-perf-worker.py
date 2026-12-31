#!/usr/bin/env python3
import json, os, subprocess, sys, time

started = time.monotonic_ns()


def emit(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()

def run_cli(args):
    cli = os.environ["TAOMNI_CLI_BIN"]
    prof = os.environ["TAOMNI_PROFILE_DIR"]
    lease_path = os.environ["TAOMNI_LEASE_FILE"]
    with open(lease_path, "r") as fh:
        token = fh.read()
    proc = subprocess.run(
        [cli, "orchestration"] + args + ["--profile-dir", prof, "--lease-stdin", "--json"],
        input=token,
        text=True,
        capture_output=True,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"benchmark CLI {args[0]} failed with status {proc.returncode}")
    return json.loads(proc.stdout)

task_id = os.environ["TAOMNI_TASK_ID"]
dispatch_id = os.environ["TAOMNI_DISPATCH_ID"]
sid = f"bench-sid-{task_id}"

# The production supervisor may retain the waiting process or resume the
# isolated session after releasing its slot. In both cases require the reply.
pending = "--resume" in sys.argv
if pending:
    assert sys.argv[sys.argv.index("--resume") + 1] == sid
    emit({"type": "system", "subtype": "init", "session_id": sid, "tools": ["Write"]})

for raw in sys.stdin:
    if not raw.strip():
        continue
    msg = json.loads(raw)
    if msg.get("type") == "user":
        text = msg["message"]["content"]
        if text.startswith("ANSWER:"):
            assert pending and "accept-latency-probe" in text
            pending = False
        else:
            assert not pending
            initial = time.monotonic_ns()
            emit({"type":"system","subtype":"init","session_id":sid,"tools":["Write"]})
            emit({**msg, "session_id":sid, "isReplay":True})
            emit({
                "type":"control_request",
                "request_id":"req-1",
                "request":{"subtype":"can_use_tool","tool_name":"Write","tool_use_id":"tu-1","input":{"path":"ok.txt"}}
            })
            resp = json.loads(sys.stdin.readline())
            assert resp["response"]["response"]["behavior"] == "allow"
            allowed = time.monotonic_ns()
            with open("ok.txt", "w") as fh:
                fh.write(f"done:{task_id}\n")
            if "Question timing" in text:
                pending = True
                asked = time.monotonic_ns()
                # Linux CLOCK_MONOTONIC is shared with the parent. No paths or lease material.
                body = f"timing:{started}:{initial}:{allowed}:{asked}"
                run_cli(["ask", "--dispatch-id", dispatch_id, "--body", body])
        emit({"type":"result","subtype":"success","session_id":sid,"is_error":False,"usage":{"input_tokens":100,"output_tokens":50}})
        if pending:
            continue
        time.sleep(0.01)
        rows = run_cli(["task-list", "--run-id", os.environ["TAOMNI_RUN_ID"]])["result"]["tasks"]
        revision = next(str(task["revision"]) for task in rows if task["id"] == task_id)
        run_cli(["worker-done", "--task-id", task_id, "--dispatch-id", dispatch_id, "--revision", revision, "--outcome", "succeeded"])
        break
