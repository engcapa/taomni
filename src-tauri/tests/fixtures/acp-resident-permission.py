#!/usr/bin/python3
"""Disposable v1 stdio peer. No loadSession and no secondary transport."""
import json
import os
from pathlib import Path
import sys
import time

home = Path(os.environ["HOME"])
log = home / "resident-sequence"
session = "private-resident-session"


def mark(step):
    with log.open("a", encoding="utf-8") as out:
        out.write(step + "\n")


def emit(message):
    print(json.dumps({"jsonrpc": "2.0", **message}), flush=True)


def require(request, expected):
    emit({
        "id": request,
        "method": "session/request_permission",
        "params": {
            "sessionId": session,
            "toolCall": {
                "toolCallId": "private-call-" + expected,
                "title": "Read",
            },
            "options": [
                {"optionId": "always", "kind": "allow_always"},
                {"optionId": "allow-7", "kind": "allow_once"},
                {"optionId": "deny-7", "kind": "reject_once"},
            ],
        },
    })
    response = json.loads(sys.stdin.readline())
    if response.get("method") == "session/cancel":
        sys.exit(0)
    assert response["id"] == request
    assert response["result"]["outcome"] == {"outcome": "selected", "optionId": expected}
    mark(expected)


for line in sys.stdin:
    message = json.loads(line)
    method = message.get("method")
    if method == "initialize":
        assert message["params"]["protocolVersion"] == 1
        mark("initialize")
        emit({"id": message["id"], "result": {
            "protocolVersion": 1,
            "agentInfo": {"name": "qa.resident", "version": "1.0"},
            "agentCapabilities": {"loadSession": False},
        }})
    elif method == "session/new":
        mark("new")
        emit({"id": message["id"], "result": {"sessionId": session}})
    elif method == "session/prompt":
        assert message["params"]["sessionId"] == session
        mark("prompt")
        require(7, "allow-7")
        require("7", "deny-7")
        for _ in range(1000):
            if (home / "finish-original").exists():
                break
            time.sleep(0.02)
        assert (home / "finish-original").exists()
        mark("end")
        emit({"id": message["id"], "result": {"stopReason": "end_turn"}})
    elif method == "session/cancel":
        break
    else:
        raise RuntimeError("Duplicate answer or unexpected operation")
