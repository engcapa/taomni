#!/usr/bin/python3
"""Isolated hosted ACP peer. Reject new prompts or a second reconnection."""
import json
import os
from pathlib import Path
import sys
import time


def receive(method):
    frame = json.loads(sys.stdin.readline())
    assert frame["jsonrpc"] == "2.0" and frame["method"] == method
    return frame


def send(**frame):
    print(json.dumps(dict(jsonrpc="2.0", **frame)), flush=True)


def update(kind, **fields):
    send(method="session/update", params={
        "sessionId": "session-qa",
        "update": dict(sessionUpdate=kind, **fields),
    })


def wait_for(path):
    deadline = time.monotonic() + 30
    while not path.exists():
        assert time.monotonic() < deadline
        time.sleep(0.04)


assert sys.argv[1:] == ["--acp"]
home = Path(os.environ["HOME"])
assert home == Path("/home/worker")
with open("/proc/net/dev", encoding="utf-8") as interfaces:
    assert [row.split(":")[0].strip() for row in interfaces.readlines()[2:]] == ["lo"]
hello = receive("initialize")
assert hello["params"]["protocolVersion"] == 2
send(id=hello["id"], result=dict(protocolVersion=2, capabilities=dict(session={}),
                               info=dict(name="reconnect.qa", version="1.0")))
first = home / "inserted"
if not first.exists():
    request = receive("session/new")
    assert request["params"]["cwd"] == os.getcwd()
    send(id=request["id"], result=dict(sessionId="session-qa"))
    prompt = receive("session/prompt")
    content = prompt["params"]["prompt"]
    followup = "RESIDENT_" in json.dumps(content)
    bad = "FAIL_REPLAY" in json.dumps(content)
    with first.open("x", encoding="utf-8") as file:
        file.write("other" if bad else "message-qa")
    update("user_message", messageId="message-qa", content=content)
    update("state_update", state="running", background=[])
    send(id=prompt["id"], result=dict(messageId="message-qa"))
    if followup:
        wait_for(home / "finish-first")
        update("state_update", state="idle", stopReason="end_turn", background=[])
        answer = receive("session/prompt")
        assert answer["id"] != prompt["id"] and answer["params"]["sessionId"] == "session-qa"
        reply = answer["params"]["prompt"]
        assert "RESIDENT_ANSWER" in json.dumps(reply)
        (home / "second").touch(exist_ok=False)
        update("user_message", messageId="answer-qa", content=reply)
        update("state_update", state="running", background=[])
        send(id=answer["id"], result=dict(messageId="answer-qa"))
    wait_for(home / "disconnect")
    raise SystemExit(0)

resume = receive("session/resume")
assert resume["params"] == {
    "sessionId": "session-qa", "replayFrom": {"type": "start"},
    "mcpServers": [], "cwd": os.getcwd(),
}
(home / "reattaching").touch(exist_ok=False)
wait_for(home / "replay")
identity = first.read_text(encoding="utf-8")
update("user_message", messageId=identity, content=[{"type": "text", "text": "retained"}])
if (home / "second").exists():
    # Keep the current identity correct even for a corrupt prior message.
    update("user_message", messageId="answer-qa", content=[{"type": "text", "text": "retained answer"}])
update("replay_complete")
if identity == "other":
    raise SystemExit(0)
update("state_update", state="running", background=[])
send(id=resume["id"], result={})
cancel = receive("session/cancel")
assert cancel["params"] == {"sessionId": "session-qa"} and "id" not in cancel
update("state_update", state="idle", stopReason="cancelled", background=[])
close = receive("session/close")
assert close["params"] == {"sessionId": "session-qa"}
send(id=close["id"], result={})
