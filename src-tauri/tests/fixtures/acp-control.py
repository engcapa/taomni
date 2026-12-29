#!/usr/bin/python3
"""Disposable, offline ACP peer for the hosted cancellation boundary."""
import json
import os
import sys


def read(method, expected=None):
    frame = json.loads(sys.stdin.readline())
    assert frame["jsonrpc"] == "2.0" and frame["method"] == method
    if expected is not None:
        assert frame["params"] == expected
    return frame


def send(**frame):
    print(json.dumps(dict(jsonrpc="2.0", **frame)), flush=True)


def update(kind, session="root", **data):
    send(method="session/update", params={
        "sessionId": session,
        "update": dict(sessionUpdate=kind, **data),
    })


assert sys.argv[1:] == ["--acp"]
assert os.environ["HOME"] == "/home/worker"
with open("/proc/net/dev", encoding="utf-8") as interfaces:
    assert [row.split(":")[0].strip() for row in interfaces.readlines()[2:]] == ["lo"]
hello = read("initialize")
assert hello["params"]["protocolVersion"] == 2
send(id=hello["id"], result=dict(protocolVersion=2, capabilities=dict(session={}),
                               info=dict(name="background.qa", version="1.0")))
session = read("session/new")
send(id=session["id"], result=dict(sessionId="root"))
prompt = read("session/prompt")
update("user_message", messageId="one", content=prompt["params"]["prompt"])
update("state_update", state="running", background=[])
send(id=prompt["id"], result=dict(messageId="one"))
if prompt["params"]["prompt"] == [{"type": "text", "text": "interrupt"}]:
    notification = read("session/cancel", dict(sessionId="root"))
    assert "id" not in notification
    update("state_update", state="idle", stopReason="cancelled", background=[])
    close = read("session/close", dict(sessionId="root"))
    send(id=close["id"], result={})
    raise SystemExit(0)
caps = dict(cancel={})
child = "private-child"
item = "private-index"
update("terminal_update", terminalId=item, capabilities=caps)
update("subagent_update", sessionId=child, capabilities=caps)
update("tool_call_update", session=child, toolCallId=item, status="in_progress",
       title="private-title", capabilities=caps)
substate = dict(state="running", background=[dict(type="tool_call", toolCallId=item)])
update("state_update", session=child, **substate)
update("subagent_update", sessionId=child, state=substate)
update("state_update", state="idle", stopReason="end_turn", background=[
    dict(type="terminal", terminalId=item), dict(type="subagent", sessionId=child)
])

call = read("tool_call/cancel", dict(toolCallId=item, sessionId=child))
send(id=call["id"], result={})
terminal = read("terminal/cancel", dict(terminalId=item, sessionId="root"))
send(id=terminal["id"], result={})
notification = read("session/cancel", dict(sessionId=child))
assert "id" not in notification
update("tool_call_update", session=child, toolCallId=item, status="cancelled")
stopped = dict(state="idle", stopReason="cancelled", background=[])
update("state_update", session=child, **stopped)
update("subagent_update", sessionId=child, state=stopped)
update("terminal_update", terminalId=item, exitStatus=dict(exitCode=0))
update("state_update", state="idle", background=[])
close = read("session/close", dict(sessionId="root"))
send(id=close["id"], result={})
