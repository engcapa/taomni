#!/usr/bin/python3
"""One isolated Codex protocol transport. No provider call, tools or user login."""
import json
import os
from pathlib import Path
import sys
import time

home = Path(os.environ["HOME"])
session = "private-resident-session"
turn = "private-turn"


def mark(step):
    with (home / "resident-sequence").open("a", encoding="utf-8") as out:
        out.write(step + "\n")


def emit(**frame):
    print(json.dumps({"jsonrpc": "2.0", **frame}), flush=True)


def require(number, item, method, expected):
    emit(id=number, method=method, params={"threadId": session, "turnId": turn, "itemId": item})
    reply = json.loads(sys.stdin.readline())
    assert reply == {"jsonrpc": "2.0", "id": number, "result": {"decision": expected}}
    mark("allow-7" if expected == "accept" else "deny-7")
    emit(method="serverRequest/resolved", params={"threadId": session, "requestId": number})


for line in sys.stdin:
    request = json.loads(line)
    method = request.get("method")
    if method == "initialize":
        mark("initialize")
        emit(id=request["id"], result={"userAgent": "codex/qa-private"})
    elif method == "initialized":
        continue
    elif method == "thread/start":
        assert request["params"]["approvalPolicy"] == "on-request"
        assert request["params"]["sandbox"] == "read-only"
        mark("new")
        emit(id=request["id"], result={"thread": {"id": session}})
    elif method == "turn/start":
        assert request["params"]["threadId"] == session
        mark("prompt")
        emit(id=request["id"], result={"turn": {"id": turn}})
        require(7, "private-call-one", "item/commandExecution/requestApproval", "accept")
        require("7", "private-call-two", "item/fileChange/requestApproval", "decline")
        for _ in range(1200):
            if (home / "finish-original").exists():
                break
            time.sleep(0.025)
        assert (home / "finish-original").exists()
        mark("end")
        emit(method="turn/completed", params={"threadId": session, "turn": {"id": turn, "status": "completed"}})
    elif method == "turn/interrupt":
        emit(id=request["id"], result={})
        break
    else:
        raise RuntimeError("Duplicate answer or unapproved thread operation")
