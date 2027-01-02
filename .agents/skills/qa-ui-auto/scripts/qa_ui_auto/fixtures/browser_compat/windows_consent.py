"""Read a Win32 TaskDialog through accessibility and bind it to the active Core.

This observer only reads UI Automation properties. The caller validates the
foreground, PID, native owner and class again before physical input.
"""
from __future__ import annotations

import ctypes
import json
from pathlib import Path
import os
import re
import subprocess

from .package import check

DETACHED = re.compile(r"#plugin=(plugin-[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12})")
OWNER = """
const detached = document.querySelector('[data-testid=plugin-detached-window]');
return {
  label: window.__TAURI_INTERNALS__?.metadata?.currentWindow?.label,
  hash: location.hash,
  detached: !!detached?.getClientRects().length,
  title: detached?.querySelector('header > span')?.innerText || document.title,
  main: !!document.querySelector('[data-testid=status-bar]')?.getClientRects().length
};
"""
# The Tauri top-level title of a detached module comes from its signed tab
# declaration. document.title still names the shell in both WebViews.
def title(state):
    check(isinstance(state, dict) and type(state.get("hash")) is str,
          "Missing diagnostic WebView ownership")
    if state.get("detached") is True:
        match = DETACHED.fullmatch(state["hash"])
        check(match and state.get("label") == "plugin-" + match[1] and state.get("main") is False
              and state.get("title") == "Tao Browser", "Wrong detached diagnostic owner")
    else:
        check(state.get("detached") is False and state.get("main") is True and not state["hash"]
              and state.get("label") == "main" and state.get("title") == "Taomni",
              "Wrong primary diagnostic owner")
    return state["title"]


READ = r"""
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]__HANDLE__)
$items = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
    [System.Windows.Automation.Condition]::TrueCondition)
if ($items.Count -gt 80) { throw 'Unexpected question' }
$controls = @(foreach ($item in $items) {
    $c = $item.Current
    $b = $c.BoundingRectangle
    $kind = $c.ControlType.ProgrammaticName
    if (!$c.IsOffscreen -and !$b.IsEmpty -and $b.Width -gt 0 -and $b.Height -gt 0) {
        $text = $c.Name
        # DirectUI exposes the command as a pane on some TaskDialog
        # providers. Keep the raw ID and class for strict validation.
        if ($c.ClassName -ceq 'CCPushButton' -and
            $kind -in @('ControlType.Button', 'ControlType.Custom', 'ControlType.Pane')) {
            $invoke = $null
            if (!$item.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern,
                                             [ref]$invoke)) { throw 'Missing command pattern' }
            $kind = 'ControlType.Button'
        }
        if ($kind -notin @('ControlType.Text', 'ControlType.Button')) {
            # The DirectUI provider can group main instruction and content
            # in one text range. Never treat a container's name or HelpText
            # as visible text, or use a text range to identify a button.
            if ($kind -notin @('ControlType.Document', 'ControlType.Group', 'ControlType.Pane',
                                'ControlType.Custom')) { continue }
            $pattern = $null
            if (!$item.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern,
                                            [ref]$pattern)) { continue }
            $ranges = $pattern.GetVisibleRanges()
            if ($ranges.Length -ne 1) { continue }
            $text = $ranges[0].GetText(4097)
            if (!$text -or $text.Length -gt 4096) { continue }
            $kind = 'ControlType.Text'
        }
        [pscustomobject]@{kind=$kind; pid=$c.ProcessId; text=[string]$text; id=[string]$c.AutomationId;
            class=[string]$c.ClassName; native=[int64]$c.NativeWindowHandle;
            enabled=[bool]$c.IsEnabled; x=[int]($b.Left+$b.Width/2); y=[int]($b.Top+$b.Height/2)}
    }
})
# Some DirectUI dialogs wrap HWNDs with private child IDs. Read the raw UIA
# path from each such HWND back to the exact dialog. Do not invoke a pattern.
$walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
$paths = @(foreach ($hwnd in @(__BUTTON_HANDLES__)) {
    $node = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$hwnd)
    $path = @()
    $attached = $false
    for ($depth=0; $depth -lt 10 -and $null -ne $node; $depth++) {
        if ([System.Windows.Automation.Automation]::Compare($node, $root)) {
            $attached = $true
            break
        }
        $c = $node.Current
        $b = $c.BoundingRectangle
        $visible = !$c.IsOffscreen -and !$b.IsEmpty -and $b.Width -gt 0 -and $b.Height -gt 0
        $invoke = $null
        $action = $node.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern,
                                             [ref]$invoke)
        $path += [pscustomobject]@{
            kind=$c.ControlType.ProgrammaticName; class=[string]$c.ClassName; pid=$c.ProcessId
            native=[int64]$c.NativeWindowHandle; enabled=[bool]$c.IsEnabled; visible=$visible
            invoke=$action; text=[string]$c.Name; id=[string]$c.AutomationId
            x=$(if ($visible) {[int]($b.Left+$b.Width/2)}); y=$(if ($visible) {[int]($b.Top+$b.Height/2)})
        }
        $node = $walker.GetParent($node)
    }
    [pscustomobject]@{hwnd=$hwnd; attached=$attached; path=$path}
})
ConvertTo-Json -InputObject @{controls=$controls; paths=$paths} -Compress -Depth 6
"""

FINAL = {"cancel-final", "confirm-off", "expire", "close-parent"}
ROUTE = ("WebRTC may connect outside this route and expose your public IP to peers. "
         "A failed web proxy will not retry directly.")
WARNING = ("Disable the Chromium sandbox just this once? A browser exploit could read or change local files. "
           "Temporary data does not provide system isolation. Use only for trusted content. "
           "A new blank window will open. Its temporary data will be cleaned up after exit. "
           "Physical erasure is not guaranteed.")
NORMAL = "Choose how to start this engine. Diagnostics always opens a new blank window."
LABELS = {"ordinary": ("Start with sandbox", "101"), "choose-off": ("Start unsandboxed diagnostics", "102"),
          "confirm-off": ("Disable sandbox for this session", "102")}
BUTTONS = {"Cancel": "2", **dict(LABELS.values())}


def caption(text):
    # The Win32 caption may contain one mnemonic marker omitted by UIA.
    text = " ".join(text.split())
    if text.count("&") == 1:
        text = re.sub(r"&(?=[a-zA-Z])", "", text)
    return text


def win32_buttons(dialog, *, inspect_wrappers=False):
    """Read actual button HWNDs when the TaskDialog provider exposes them."""
    import win32gui as gui
    import win32process

    thread, pid = win32process.GetWindowThreadProcessId(dialog.handle)
    check(thread and pid == dialog.pid, "Wrong Windows dialog thread")

    def owned(hwnd):
        return (win32process.GetWindowThreadProcessId(hwnd) == (thread, dialog.pid)
                and gui.GetAncestor(hwnd, 2) == dialog.handle)

    def wrapper_chain(hwnd):
        # CtrlNotifySink can be the native parent of a DirectUI push button.
        # Accept exactly the two known paths. Pin each HWND across the UIA
        # read so replacement in the same process cannot change the target.
        def parent_of(child):
            parent = gui.GetAncestor(child, 1)
            check(parent and parent != child and owned(parent) and gui.IsWindowVisible(parent)
                  and gui.IsWindowEnabled(parent), "Changed Windows button parent")
            return parent

        parent = parent_of(hwnd)
        chain = [parent]
        if gui.GetClassName(parent) == "CtrlNotifySink":
            chain.append(parent_of(parent))
        container = chain[-1]
        check(gui.GetClassName(container) == "DirectUIHWND",
              "Unknown Windows button outside DirectUI (depth " + str(len(chain)) + ")")
        check(gui.GetAncestor(container, 1) == dialog.handle, "Detached DirectUI container")
        return tuple(chain)

    check(gui.GetForegroundWindow() == dialog.handle and owned(dialog.handle)
          and gui.GetClassName(dialog.handle) == "#32770", "Changed Windows dialog")
    found, assigned = {}, set()

    def collect(hwnd, _):
        if not gui.IsWindowVisible(hwnd) or gui.GetClassName(hwnd).lower() != "button":
            return True
        check(owned(hwnd) and gui.IsWindowEnabled(hwnd), "Disabled or replaced Windows button")
        key = gui.GetDlgCtrlID(hwnd)
        check(type(key) is int and -(2**31) <= key < 2**32, "Invalid Windows control ID")
        wrapper = str(key) not in BUTTONS.values()
        if wrapper:
            check(inspect_wrappers, "Unexpected private Windows button ID")
            chain = wrapper_chain(hwnd)
        if key not in (0, -1, 65535, 4294967295):
            check(key not in assigned, "Duplicate assigned Windows button ID")
            assigned.add(key)
        # GetWindowText is not a cross-process control text reader. Use a
        # bounded, read-only WM_GETTEXT on this verified native Button.
        buf = ctypes.create_unicode_buffer(128)
        ok, copied = gui.SendMessageTimeout(hwnd, 0x000D, len(buf), ctypes.addressof(buf), 2, 500)
        check(ok and 0 < copied < len(buf) - 1 and copied == len(buf.value), "Unreadable Windows button")
        text = caption(buf.value)
        check(text in BUTTONS and (wrapper or BUTTONS[text] == str(key)), "Wrong native Windows action")
        check(BUTTONS[text] not in found, "Duplicate native Windows action")
        left, top, right, bottom = gui.GetWindowRect(hwnd)
        x, y = (left + right) // 2, (top + bottom) // 2
        check(right > left and bottom > top and gui.WindowFromPoint((x, y)) == hwnd and owned(hwnd),
              "Obscured or changed Windows button")
        row = dict(kind="ControlType.Button", id=str(key), pid=dialog.pid, text=text, x=x, y=y,
                   enabled=True, hwnd=hwnd)
        if wrapper:
            row.update(wrapper=True, chain=chain)
        found[BUTTONS[text]] = row
        return True

    gui.EnumChildWindows(dialog.handle, collect, None)
    return [found[k] for k in sorted(found)]


def control_kind(key):
    if key == 0:
        return "zero"
    if key in (-1, 65535, 4294967295):
        return "unassigned"
    return "ordinary" if 0 < key < 65535 else "extended"


def action_id(item):
    # The TaskDialog CCPushButton pane uses CommandButton_<n> for a custom
    # TASKDIALOG_BUTTON. Only its exact class may supply this form of ID.
    value = item.get("id")
    if item.get("class") == "CCPushButton" and isinstance(value, str):
        value = value.removeprefix("CommandButton_")
    return value if value in BUTTONS.values() else None


def bind_wrappers(buttons, paths, pid):
    """Resolve a DirectUI wrapper only from its own unique, numeric UIA action."""
    pending = [row for row in buttons if row.get("wrapper")]
    check(isinstance(paths, list) and len(paths) == len(pending), "Missing Windows button paths")
    result = [row for row in buttons if not row.get("wrapper")]
    for button, proof in zip(pending, paths):
        check(isinstance(proof, dict) and proof.get("attached") is True
              and proof.get("hwnd") == button["hwnd"], "Detached Windows button path")
        nodes = proof.get("path")
        check(isinstance(nodes, list) and 0 < len(nodes) < 10
              and all(isinstance(node, dict) and node.get("pid") == pid for node in nodes)
              and nodes[0].get("native") == button["hwnd"], "Wrong Windows button path owner")
        allowed = (0, button["hwnd"], *button.get("chain", ()))
        check(all(node.get("native") in allowed for node in nodes), "Foreign Windows button ancestor")
        actions = [node for node in nodes if action_id(node)]
        check(actions, "Missing DirectUI button identity (" + control_kind(int(button["id"])) + ")")
        check(len(actions) == 1, "Ambiguous DirectUI button identity")
        action, = actions
        check((action.get("kind") == "ControlType.Button" or
               action.get("kind") in ("ControlType.Custom", "ControlType.Pane")
               and action.get("class") == "CCPushButton")
              and action.get("native") in (0, button["hwnd"])
              and action.get("invoke") is True and action.get("visible") is True
              and action.get("enabled") is True, "Invalid DirectUI action provider")
        check(type(action.get("text")) is str and caption(action["text"]) == button["text"]
              and action_id(action) == BUTTONS[button["text"]]
              and all(type(action.get(axis)) is int and abs(action[axis] - button[axis]) <= 1
                      for axis in ("x", "y")), "Conflicting DirectUI and native actions")
        row = dict(button, id=action_id(action))
        if "chain" in button:
            row["private_id"] = button["id"]
            del row["chain"]
        del row["wrapper"]
        result.append(row)
    return result


def point(controls, pid, bounds, action, fixed, native=()):
    check(isinstance(controls, list) and 0 < len(controls) <= 80, "No visible Windows question controls")
    left, top, width, height = bounds
    texts, buttons, observed = [], {}, set()
    wrappers = {row["hwnd"]: row for row in native if "private_id" in row}
    for index, item in enumerate([*controls, *native]):
        from_hwnd = index >= len(controls)
        check(isinstance(item, dict) and item.get("pid") == pid and type(item.get("text")) is str
              and "wrapper" not in item
              and type(item.get("x")) is int and type(item.get("y")) is int
              and item.get("kind") in ("ControlType.Text", "ControlType.Button"),
              "Unexpected Windows question control")
        x, y = item["x"] - left, item["y"] - top
        if not (0 <= x < width and 0 <= y < height):
            # Ignore only non-client decorations, never a dialog action.
            check(not from_hwnd and (item["kind"] != "ControlType.Button" or
                  (caption(item["text"]) not in BUTTONS and not action_id(item))),
                  "Windows button outside its dialog")
            continue
        text = " ".join(item["text"].split())
        if item["kind"] == "ControlType.Text":
            # A heading must occupy an entire UIA line. Preserve the lines
            # for that check, then normalize layout wrapping for the body.
            texts.extend(" ".join(line.split()) for line in item["text"].splitlines() if line.strip())
        else:
            text = caption(text)
            control_id = item.get("id")
            check(isinstance(control_id, str), "Unexpected Windows action ID")
            check(text in BUTTONS, "Wrong Windows action label")
            check(item.get("enabled") is True, "Disabled Windows question action")
            if not from_hwnd and item.get("native") in wrappers and not action_id(item):
                # Both a raw Button leaf and its command pane may appear
                # in FindAll. The leaf is never a separate authorization.
                row = wrappers.pop(item["native"])
                check(item.get("class") == "Button" and control_id in ("", row["private_id"])
                      and text == row["text"] and abs(row["x"] - item["x"]) <= 1
                      and abs(row["y"] - item["y"]) <= 1, "Conflicting DirectUI leaf")
                continue
            control_id = action_id(item)
            check(control_id == BUTTONS[text], "Changed Windows action ID")
            check((from_hwnd, text) not in observed, "Ambiguous Windows question action")
            observed.add((from_hwnd, text))
            if text in buttons:
                _, px, py = buttons[text]
                check(from_hwnd and abs(px - x) <= 1 and abs(py - y) <= 1, "Conflicting Windows button owners")
            buttons[text] = (control_id, x, y)
    check(len({BUTTONS[text] for text in buttons}) == len(buttons), "Duplicate Windows action ID")
    check(len({(x, y) for _, x, y in buttons.values()}) == len(buttons), "Overlapping Windows actions")
    final = action in FINAL
    allowed = ({"Cancel", LABELS["confirm-off"][0]} if final else
               {"Cancel", LABELS["ordinary"][0], LABELS["choose-off"][0]})
    check(buttons.keys() <= allowed, "Windows question actions from a different prompt")
    heading = "Confirm unsandboxed diagnostics" if final else "Start Tao Browser"
    route = "Web route " + ("Fixed proxy" if fixed else "Direct")
    body = " ".join(texts)
    required = {"heading": heading in texts, "route": route + " " + ROUTE in body,
                "cancel": "Cancel" in buttons}
    if final:
        required.update(warning=WARNING in body, confirm="Disable sandbox for this session" in buttons)
    else:
        required.update(identity="Identity " in body, explanation=NORMAL in body,
                        sandbox="Start with sandbox" in buttons)
    # Report the failed predicates only. A name, path or screenshot of a
    # live TaskDialog must not be embedded in the test failure message.
    missing = [name for name, present in required.items() if not present]
    if not buttons:
        missing.append("no-action-controls")
    check(not missing, "Missing Windows question evidence (" + ",".join(missing) + ")")
    label, expected = LABELS.get(action, ("Cancel", "2"))
    check(label in buttons, "Missing requested Windows question action")
    control_id, x, y = buttons[label]
    check(control_id == expected, "Wrong Windows question button identity")
    return x, y


def locate(device, dialog, action, fixed):
    check(type(dialog.handle) is int and 0 < dialog.handle < 2**63,
          "Invalid Windows question handle")
    device.ensure(dialog)
    before = win32_buttons(dialog, inspect_wrappers=True)
    handles = [row["hwnd"] for row in before if row.get("wrapper")]
    check(all(type(h) is int and 0 < h < 2**63 for h in handles)
          and len(set(handles)) == len(handles) <= 3, "Invalid native button handles")
    script = READ.replace("__HANDLE__", str(dialog.handle)).replace(
        "__BUTTON_HANDLES__", ",".join(str(h) for h in handles))
    exe = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    result = subprocess.run([str(exe), "-NoLogo", "-NoProfile", "-NonInteractive", "-Command",
                             script],
                            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                            creationflags=subprocess.CREATE_NO_WINDOW, timeout=8, check=False)
    check(result.returncode == 0 and 0 < len(result.stdout) <= 65536, "No bounded Windows question evidence")
    device.ensure(dialog)
    check(win32_buttons(dialog, inspect_wrappers=True) == before,
          "Windows question buttons changed during observation")
    snapshot = json.loads(result.stdout)
    check(isinstance(snapshot, dict) and set(snapshot) == {"controls", "paths"}, "Invalid Windows button proof")
    native = bind_wrappers(before, snapshot["paths"], dialog.pid)
    return point(snapshot["controls"], dialog.pid, device.port.rect(dialog), action, fixed, native)
