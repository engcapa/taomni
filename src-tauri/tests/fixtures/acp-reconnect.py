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


def update(kind, session="session-qa", **fields):
    send(method="session/update", params={
        "sessionId": session,
        "update": dict(sessionUpdate=kind, **fields),
    })


def open_history(resume=False):
    caps = dict(cancel={})
    state = dict(state="running", background=[])
    update("terminal_update", terminalId="private-ended-terminal", capabilities=caps)
    update("tool_call_update", toolCallId="private-ended-tool", status="in_progress", capabilities=caps)
    update("subagent_update", sessionId="private-ended-child", state=state, capabilities=caps)
    if not resume:
        update("user_message", session="private-ended-child", messageId="past-child-message")
        update("state_update", session="private-ended-child", **state)


def close_history(resume=False, drift=False):
    # Keep the complete live set unchanged. One incompatible historical
    # result must still prevent the replacement from obtaining authority.
    update("terminal_update", terminalId="private-ended-terminal", exitStatus=dict(exitCode=0 if drift else 7))
    update("tool_call_update", toolCallId="private-ended-tool", status="failed")
    stopped = dict(state="idle", stopReason="end_turn", background=[])
    if not resume:
        update("state_update", session="private-ended-child", **stopped)
    update("subagent_update", sessionId="private-ended-child", state=stopped)


def verify_history_child():
    update("user_message", session="private-ended-child", messageId="past-child-message")
    update("replay_complete", session="private-ended-child")
    update("state_update", session="private-ended-child", state="idle", stopReason="end_turn", background=[])


def running_background(resume=False, drift=False, mixed=False):
    # Replaying the same number of entities under different IDs is invalid.
    item = "private-other" if drift else "private-terminal"
    child = "private-child"
    caps = dict(cancel={})
    state = dict(state="running", background=[])
    update("terminal_update", terminalId=item, capabilities=caps)
    update("tool_call_update", toolCallId="private-tool", status="in_progress", capabilities=caps)
    update("subagent_update", sessionId=child, state=state, capabilities=caps)
    update("user_message", session=child, messageId="private-child-message",
           content=[{"type": "text", "text": "child"}])
    if resume:
        update("replay_complete", session=child)
    update("state_update", session=child, **state)
    active = [
        dict(type="terminal", terminalId=item),
        dict(type="tool_call", toolCallId="private-tool"),
        dict(type="subagent", sessionId=child),
    ]
    if mixed and not resume:
        update("state_update", state="idle", stopReason="end_turn", background=active + [
            dict(type="terminal", terminalId="private-ended-terminal"),
            dict(type="tool_call", toolCallId="private-ended-tool"),
            dict(type="subagent", sessionId="private-ended-child"),
        ])
        wait_for(home / "retire-background")
        close_history()
    update("state_update", state="idle", stopReason="end_turn", background=active)


PARENT = "private-parent"
NESTED = "private-deep-child"
DEEP_TERM = "private-deep-terminal"
DEEP_TOOL = "private-deep-tool"
CANCEL = dict(cancel={})
ANCESTRY = [dict(type="subagent", sessionId=NESTED)]
INNER = [dict(type="terminal", terminalId=DEEP_TERM), dict(type="tool_call", toolCallId=DEEP_TOOL)]


def direct_items():
    update("terminal_update", terminalId="private-terminal", capabilities=CANCEL)
    update("tool_call_update", toolCallId="private-tool", status="in_progress", capabilities=CANCEL)


def tree_root():
    direct_items()
    update("subagent_update", sessionId=PARENT, capabilities=CANCEL, state=dict(state="running", background=ANCESTRY))


OLD_ROOT = "private-closed-direct"
OLD_CHILD = "private-closed-descendant"
OLD_TERM = "private-closed-leaf"
OLD_TOOL = "private-closed-call"
OLD_LIST = [dict(type="terminal", terminalId=OLD_TERM)]
BEFORE = INNER + [dict(type="subagent", sessionId=OLD_CHILD), dict(type="tool_call", toolCallId=OLD_TOOL)]
EMPTY = dict(state="idle", stopReason="end_turn", background=[])


def tree_branch(complete=False):
    update("subagent_update", session=PARENT, sessionId=NESTED, capabilities=CANCEL,
           state=dict(state="running", background=BEFORE if complete else INNER))


def older_child(resume=False, drift=False):
    update("user_message", session=OLD_CHILD, messageId="private-original-child")
    update("terminal_update", session=OLD_CHILD, terminalId=OLD_TERM, capabilities=CANCEL)
    if resume:
        # Only the original outcome in the deepest completed branch changes.
        update("terminal_update", session=OLD_CHILD, terminalId=OLD_TERM,
               exitStatus=dict(exitCode=8 if drift else 7))
        update("replay_complete", session=OLD_CHILD)
        update("state_update", session=OLD_CHILD, **EMPTY)
    else:
        update("state_update", session=OLD_CHILD, state="running", background=OLD_LIST)


def older_items(resume=False):
    update("tool_call_update", session=NESTED, toolCallId=OLD_TOOL, status="in_progress", capabilities=CANCEL)
    update("subagent_update", session=NESTED, sessionId=OLD_CHILD,
           state=dict(state="running", background=OLD_LIST), capabilities=CANCEL)
    if resume:
        close_items(resume=True)
    else:
        older_child()


def close_items(resume=False):
    update("tool_call_update", session=NESTED, toolCallId=OLD_TOOL, status="completed")
    if not resume:
        update("terminal_update", session=OLD_CHILD, terminalId=OLD_TERM, exitStatus=dict(exitCode=7))
        update("state_update", session=OLD_CHILD, **EMPTY)
    update("subagent_update", session=NESTED, sessionId=OLD_CHILD, state=EMPTY)


def tree_leaves(drift=False):
    # Counts, IDs and the held root stay the same. Changing a terminal's
    # owning session alone must make this replay ineligible.
    update("terminal_update", session=PARENT if drift else NESTED, terminalId=DEEP_TERM, capabilities=CANCEL)
    update("tool_call_update", session=NESTED, toolCallId=DEEP_TOOL, status="in_progress", capabilities=CANCEL)


def tree_live(resume=False, drift=False, archived=False):
    if archived and not resume:
        update("terminal_update", terminalId=OLD_ROOT, capabilities=CANCEL)
    tree_root()
    update("user_message", session=PARENT, messageId="parent-turn")
    if resume:
        tree_branch(complete=archived)
        update("replay_complete", session=PARENT)
    tree_branch(complete=archived and not resume)
    update("state_update", session=PARENT, state="running", background=ANCESTRY)
    update("user_message", session=NESTED, messageId="deep-turn")
    if resume:
        tree_leaves()
        if archived:
            older_items(resume=True)
        update("replay_complete", session=NESTED)
    tree_leaves(drift=drift and not archived)
    active = [
        dict(type="terminal", terminalId="private-terminal"),
        dict(type="tool_call", toolCallId="private-tool"),
        dict(type="subagent", sessionId=PARENT),
    ]
    if archived and not resume:
        older_items()
        update("state_update", session=NESTED, state="running", background=BEFORE)
        update("state_update", state="idle", stopReason="end_turn",
               background=active + [dict(type="terminal", terminalId=OLD_ROOT)])
        wait_for(home / "retire-background")
        close_items()
        tree_branch()
        update("terminal_update", terminalId=OLD_ROOT, exitStatus=dict(exitCode=0))
    update("state_update", session=NESTED, state="running", background=INNER)
    if archived and resume:
        older_child(resume=True, drift=drift)
    update("state_update", state="idle", stopReason="end_turn", background=active)


def tree_idle(background):
    report = dict(state="idle", stopReason="end_turn", background=background)
    update("state_update", session=NESTED, **report)
    update("subagent_update", session=PARENT, sessionId=NESTED, state=report)


def close_deep_leaves():
    update("terminal_update", session=NESTED, terminalId=DEEP_TERM, exitStatus=dict(exitCode=0))
    update("tool_call_update", session=NESTED, toolCallId=DEEP_TOOL, status="completed")


def retire_all_children():
    wait_for(home / "retire-children")
    close_deep_leaves()
    tree_idle([])
    update("state_update", session=PARENT, **EMPTY)
    update("subagent_update", sessionId=PARENT, state=EMPTY)
    direct_report()


def direct_report():
    update("state_update", state="idle", stopReason="end_turn", background=[
        dict(type="terminal", terminalId="private-terminal"),
        dict(type="tool_call", toolCallId="private-tool"),
    ])


def replay_all_children(drift):
    # No retired identifier ever appears in a new live list, even when
    # the owner's terminal and tool are still waiting at the root.
    direct_items()
    update("user_message", session=PARENT, messageId="parent-turn")
    tree_branch(complete=True)
    update("subagent_update", session=PARENT, sessionId=NESTED, state=EMPTY)
    update("replay_complete", session=PARENT)
    update("state_update", session=PARENT, **EMPTY)
    update("user_message", session=NESTED, messageId="deep-turn")
    tree_leaves()
    close_deep_leaves()
    older_items(resume=True)
    update("replay_complete", session=NESTED)
    update("state_update", session=NESTED, **EMPTY)
    older_child(resume=True, drift=drift)
    direct_report()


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
background = home / "background"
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
    if "BACKGROUND" in json.dumps(content):
        wait_for(home / "hold-background")
        with background.open("x", encoding="utf-8") as marker:
            marker.write("drift" if "BACKGROUND_DRIFT" in json.dumps(content) else "match")
        mixed = "HISTORY_BACKGROUND" in json.dumps(content)
        if mixed:
            (home / "history").touch(exist_ok=False)
            open_history()
        if "TREE_BACKGROUND" in json.dumps(content):
            (home / "tree").touch(exist_ok=False)
            archived = "ARCHIVED_TREE_BACKGROUND" in json.dumps(content)
            if archived:
                (home / "archived").touch(exist_ok=False)
            tree_live(archived=archived)
            if "ROOT_ARCHIVED_TREE_BACKGROUND" in json.dumps(content):
                (home / "retired-children").touch(exist_ok=False)
                retire_all_children()
        else:
            running_background(mixed=mixed)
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
mixed = (home / "history").exists()
tree = (home / "tree").exists()
archived = (home / "archived").exists()
direct_only = (home / "retired-children").exists()
assert not direct_only or (tree and archived and not mixed)
drift = background.exists() and background.read_text(encoding="utf-8") == "drift"
if mixed:
    open_history(resume=True)
    close_history(resume=True, drift=drift)
if tree:
    if archived:
        update("terminal_update", terminalId=OLD_ROOT, capabilities=CANCEL)
        update("terminal_update", terminalId=OLD_ROOT, exitStatus=dict(exitCode=0))
    tree_root()
    if direct_only:
        update("subagent_update", sessionId=PARENT, state=EMPTY)
update("replay_complete")
if mixed:
    verify_history_child()
if identity == "other":
    raise SystemExit(0)
if background.exists():
    if direct_only:
        replay_all_children(drift)
    elif tree:
        tree_live(resume=True, drift=drift, archived=archived)
    else:
        running_background(resume=True, drift=drift and not mixed, mixed=mixed)
    send(id=resume["id"], result={})
    if drift:
        # Keep the replacement alive. A self-inflicted EOF could mask an
        # incorrect decision that accepted a different terminal identity.
        line = sys.stdin.readline()
        if line:
            assert json.loads(line)["method"] == "session/close"
        raise SystemExit(0)
    cancel = receive("terminal/cancel")
    if tree and not direct_only:
        assert cancel["params"] == {"sessionId": NESTED, "terminalId": DEEP_TERM}
    else:
        assert cancel["params"] == {"sessionId": "session-qa", "terminalId": "private-terminal"}
    send(id=cancel["id"], result={})
    if tree and not direct_only:
        wait_for(home / "hold-descendants")
        tree_idle(INNER)
    wait_for(home / "finish-background")
    if tree and not direct_only:
        close_deep_leaves()
        tree_idle([])
    update("terminal_update", terminalId="private-terminal", exitStatus=dict(exitCode=0))
    update("tool_call_update", toolCallId="private-tool", status="completed")
    stopped = dict(state="idle", stopReason="end_turn", background=[])
    if not direct_only:
        root_child = PARENT if tree else "private-child"
        update("state_update", session=root_child, **stopped)
        update("subagent_update", sessionId=root_child, state=stopped)
    update("state_update", **stopped)
else:
    update("state_update", state="running", background=[])
    send(id=resume["id"], result={})
    cancel = receive("session/cancel")
    assert cancel["params"] == {"sessionId": "session-qa"} and "id" not in cancel
    update("state_update", state="idle", stopReason="cancelled", background=[])
close = receive("session/close")
assert close["params"] == {"sessionId": "session-qa"}
send(id=close["id"], result={})
