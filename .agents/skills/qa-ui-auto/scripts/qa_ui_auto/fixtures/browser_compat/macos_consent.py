"""Read a native NSAlert sheet without granting OS access or invoking controls."""
from __future__ import annotations

from dataclasses import dataclass

from .monitor import until
from .package import check
# Core builds the same Question for AppKit and TaskDialog. Only the
# Windows provider uses numeric command IDs.
from .windows_consent import FINAL, LABELS, NORMAL, ROUTE, WARNING

_LAYOUT = {"AXGroup", "AXLayoutArea", "AXLayoutItem", "AXPane", "AXScrollArea", "AXSplitGroup"}


@dataclass(frozen=True)
class Question:
    sheet: object
    button: object
    bounds: tuple
    point: tuple
    controls: tuple


def _text(value):
    if not isinstance(value, str) or len(value) > 4096:
        return ""
    # Core wraps the controlled identity label in first-strong isolation.
    return " ".join(value.replace("\u2068", "").replace("\u2069", "").split())


def _controls(port, sheet, pid, bounds):
    left, top, width, height = bounds
    queue = [(sheet, 0)]
    count = 0
    for node, depth in queue:
        children = port.attribute(node, "AXChildren")
        check(children is not None and depth < 8 and count + len(children) <= 80,
              "Unbounded or missing AppKit question tree")
        count += len(children)
        for child in children:
            role = port.attribute(child, "AXRole")
            check(port.ax.AXUIElementGetPid(child, None) == (0, pid)
                  and port.attribute(child, "AXParent") == node
                  and not port.attribute(child, "AXHidden"), "Changed AppKit question control owner or visibility")
            if role in _LAYOUT:
                queue.append((child, depth + 1))
                continue
            if role in {"AXImage", "AXSeparator"}:
                continue
            check(role in {"AXStaticText", "AXButton"}, "Unexpected AppKit question control")
            box = port.bounds(child, pid)
            check(box and len(box) == 4, "Missing AppKit control bounds")
            x, y, w, h = box
            check(left <= x < x + w <= left + width and top <= y < y + h <= top + height,
                  "AppKit question control outside the attached sheet")
            if role == "AXButton":
                # PyObjC can bridge AXEnabled as CFBoolean or Python bool.
                check(port.attribute(child, "AXEnabled") == 1, "Disabled AppKit question button")
                label = _text(port.attribute(child, "AXTitle"))
            else:
                label = _text(port.attribute(child, "AXValue") or port.attribute(child, "AXTitle"))
            yield role, label, child, box


def _observe(device, dialog, parent, action, fixed, *, missing=None):
    port = device.port
    check(action in FINAL | {"ordinary", "choose-off", "cancel-start", "decline"},
          "Unknown AppKit diagnostic action")
    device.ensure(parent, focused=False)
    device.ensure(dialog)
    _, owner = port.target(parent)
    sheets = port.sheets(owner)
    check(dialog.pid == parent.pid and dialog.handle != parent.handle and len(sheets) == 1
          and port.matches(sheets[0], dialog) and port.foreground() == dialog.handle,
          "Changed AppKit question sheet or foreground owner")
    sheet = sheets[0]
    bounds = port.rect(dialog)
    controls = tuple(_controls(port, sheet, dialog.pid, bounds))
    labels = [text for role, text, _, _ in controls if role == "AXStaticText"]
    buttons = [(text, node, box) for role, text, node, box in controls if role == "AXButton"]
    final = action in FINAL
    heading = "Confirm unsandboxed diagnostics" if final else "Start Tao Browser"
    route = "Web route " + ("Fixed proxy" if fixed else "Direct") + " " + ROUTE
    identities = ("Atlas",) if fixed else ("Default", "Private")
    explanations = [WARNING] if final else ["Identity " + name + " " + NORMAL for name in identities]
    # During sheet presentation the labels and button frames can arrive in
    # separate updates. Never infer any missing button from its screen order.
    body = " ".join(text for text in labels if text != heading)
    if labels.count(heading) != 1 or body not in [text + " " + route for text in explanations]:
        if missing is not None:
            # Narrow failures without recording a real name or sheet contents.
            missing[:] = [name for name, ok in (
                ("heading", labels.count(heading) == 1),
                ("warning" if final else "identity", any(body.startswith(text + " ") for text in explanations)),
                ("route", body.endswith(" " + route)),
            ) if not ok] or ["extra-text"]
        return None
    expected = {"Cancel", LABELS["confirm-off"][0]} if final else {
        "Cancel", LABELS["ordinary"][0], LABELS["choose-off"][0]}
    check(len(buttons) == len(expected) and {label for label, _, _ in buttons} == expected,
          "Missing, duplicate or unexpected AppKit question action")
    for i, (_, _, (x, y, w, h)) in enumerate(buttons):
        for _, _, (bx, by, bw, bh) in buttons[:i]:
            check(x + w <= bx or bx + bw <= x or y + h <= by or by + bh <= y,
                  "Overlapping AppKit question actions")
    cancel = port.attribute(sheet, "AXCancelButton")
    check(cancel is None or any(label == "Cancel" and node == cancel for label, node, _ in buttons),
          "Wrong AppKit question cancel action")
    wanted = LABELS[action][0] if action in LABELS else "Cancel"
    _, button, (x, y, w, h) = next(item for item in buttons if item[0] == wanted)
    cx, cy = x + w // 2, y + h // 2
    # The global AX hit test must return the actual button at the physical
    # Quartz point. A matching title on a covered or sibling control is unsafe.
    ax = port.ax
    error, hit = ax.AXUIElementCopyElementAtPosition(ax.AXUIElementCreateSystemWide(), cx, cy, None)
    check(error == 0 and hit == button, "AppKit question action is occluded or changed")
    return Question(sheet, button, bounds, (cx - bounds[0], cy - bounds[1]), controls)


def locate(device, dialog, parent, action, fixed):
    from ...steps import StepError
    missing = []
    try:
        return until(lambda: _observe(device, dialog, parent, action, fixed, missing=missing),
                     "Missing complete AppKit question", 12, .2)
    except StepError as exc:
        if missing:
            raise StepError(f"{exc} ({','.join(missing)})") from exc
        raise


def confirm(device, dialog, parent, action, fixed, question):
    check(_observe(device, dialog, parent, action, fixed) == question,
          "Changed AppKit question or action before physical input")
