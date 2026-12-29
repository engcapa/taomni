#!/usr/bin/python3
"""Hosted isolated control frames only. No actual account, tool or service."""
import json
import os
from pathlib import Path
import sys
import time


home = Path(os.environ["HOME"])
session = "private-resident-session"
args = sys.argv[1:]
assert "--restricted" in args and "--replay-user-messages" in args
assert args[args.index("--permission-prompts") + 1] == "host"
for name in ("--input-format", "--output-format"):
    assert args[args.index(name) + 1] == "stream-json"
assert "Write" in args[args.index("--disallowedTools") + 1].split(",")


def mark(step):
    with (home / "resident-sequence").open("a", encoding="utf-8") as log:
        log.write(step + "\n")


def emit(**frame):
    print(json.dumps({"session_id": session, **frame}), flush=True)


def wait_for(name):
    for _ in range(1200):
        if (home / name).exists():
            return
        time.sleep(0.025)
    raise RuntimeError("Missing synchronization point")


def request(identifier, number):
    arguments = {"file_path": "private-call", "offset": number, "limit": 2}
    emit(type="control_request", request_id=identifier, request={
        "subtype": "can_use_tool", "tool_name": "Read",
        "tool_use_id": "private-call-" + str(number), "input": arguments
    })
    return arguments


def require(identifier, number, allow):
    arguments = request(identifier, number)
    reply = json.loads(sys.stdin.readline())
    result = ({"behavior": "allow", "updatedInput": arguments} if allow else
              {"behavior": "deny", "message": "denied by supervisor approval"})
    assert reply == {"type": "control_response", "response": {
        "subtype": "success", "request_id": identifier, "response": result}}
    mark("allow-7" if allow else "deny-7")


prompt = json.loads(sys.stdin.readline())
assert prompt["type"] == "user" and prompt["message"]["role"] == "user"
mark("initialize")
emit(type="system", subtype="init", tools=["Read"])
mark("new")
emit(type="user", message=prompt["message"], isReplay=True, parent_tool_use_id=None)
mark("prompt")
require("7", 1, True)
require("07", 2, False)
request("withdraw", 3)
wait_for("cancel-original")
emit(type="control_cancel_request", request_id="withdraw", tool_use_id="private-call-3")
wait_for("finish-original")
mark("end")
emit(type="result", subtype="success", is_error=False)
for line in sys.stdin:
    frame = json.loads(line)
    if frame.get("type") == "control_request" and frame["request"]["subtype"] == "interrupt":
        break
    mark("unexpected-response")
    raise RuntimeError("Duplicate response or unapproved prompt")
