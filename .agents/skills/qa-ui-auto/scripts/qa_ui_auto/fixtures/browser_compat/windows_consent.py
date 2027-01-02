"""Read a Win32 TaskDialog through accessibility and bind it to the active Core.

This observer only reads UI Automation properties. The caller validates the
foreground, PID, native owner and class again before physical input.
"""
from __future__ import annotations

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
    if (!$c.IsOffscreen -and !$b.IsEmpty -and $b.Width -gt 0 -and $b.Height -gt 0 -and
        $kind -in @('ControlType.Text', 'ControlType.Button')) {
        [pscustomobject]@{kind=$kind; pid=$c.ProcessId; text=$c.Name; id=$c.AutomationId;
            enabled=$c.IsEnabled; x=[int]($b.Left+$b.Width/2); y=[int]($b.Top+$b.Height/2)}
    }
})
ConvertTo-Json -InputObject $controls -Compress -Depth 3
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


def point(controls, pid, bounds, action, fixed):
    check(isinstance(controls, list) and 0 < len(controls) <= 80, "No visible Windows question controls")
    left, top, width, height = bounds
    texts, buttons = [], {}
    for item in controls:
        check(isinstance(item, dict) and item.get("pid") == pid and type(item.get("text")) is str
              and type(item.get("x")) is int and type(item.get("y")) is int
              and item.get("kind") in ("ControlType.Text", "ControlType.Button"),
              "Unexpected Windows question control")
        x, y = item["x"] - left, item["y"] - top
        if not (0 <= x < width and 0 <= y < height):
            continue
        text = " ".join(item["text"].split())
        if item["kind"] == "ControlType.Text":
            texts.append(text)
        elif item.get("enabled") is True:
            check(text not in buttons, "Ambiguous Windows question action")
            buttons[text] = (item.get("id"), x, y)
    final = action in FINAL
    heading = "Confirm unsandboxed diagnostics" if final else "Start Tao Browser"
    route = "Web route " + ("Fixed proxy" if fixed else "Direct")
    body = " ".join(texts)
    check(heading in texts and route + " " + ROUTE in body
          and ((WARNING in body and "Disable sandbox for this session" in buttons) if final else
               ("Identity " in body and NORMAL in body and "Start with sandbox" in buttons))
          and "Cancel" in buttons, "Missing Windows route, identity, warning or safe cancellation")
    label, expected = LABELS.get(action, ("Cancel", "2"))
    check(label in buttons, "Missing requested Windows question action")
    control_id, x, y = buttons[label]
    check(isinstance(control_id, str) and (not control_id.isdecimal() or control_id == expected),
          "Wrong Windows question button identity")
    return x, y


def locate(device, dialog, action, fixed):
    check(type(dialog.handle) is int and 0 < dialog.handle < 2**63,
          "Invalid Windows question handle")
    exe = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    result = subprocess.run([str(exe), "-NoLogo", "-NoProfile", "-NonInteractive", "-Command",
                             READ.replace("__HANDLE__", str(dialog.handle))],
                            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                            creationflags=subprocess.CREATE_NO_WINDOW, timeout=8, check=False)
    check(result.returncode == 0 and 0 < len(result.stdout) <= 65536, "No bounded Windows question evidence")
    return point(json.loads(result.stdout), dialog.pid, device.port.rect(dialog), action, fixed)
