"""Check a controlled fixture anchor, without inspecting or operating other windows."""
from __future__ import annotations

import json
import math
from pathlib import Path
import subprocess

from .steps import StepError


def _unique_fields(pairs):
    value = dict(pairs)
    if len(value) != len(pairs):
        raise ValueError("duplicate observer field")
    return value


def original_slot_point(anchor, geometry, viewport, slot, x, y):
    # Limit this second source of document identity to the original controlled
    # public/changed/slow download and same-window links under investigation.
    if anchor not in {"671-03", "671-09", "671-11", "671-19"}:
        return None
    dims = [viewport.get("width"), viewport.get("height")]
    values = [slot.get(k) for k in ("x", "y", "width", "height")]
    if any(type(v) not in (int, float) or not math.isfinite(v) for v in dims + values):
        return None
    vw, vh = dims
    left, top, width, height = values
    if not (vw > 0 and vh > 0 and width > 0 and height > 0 and left >= 0 and top >= 0
            and left+width <= vw and top+height <= vh):
        return None
    sx, sy = geometry["width"]/vw, geometry["height"]/vh
    l, t = round(left*sx), round(top*sy)
    return [geometry["x"]+l, geometry["y"]+t, round((left+width)*sx)-l,
            round((top+height)*sy)-t, x, y]


def lookup(pid, title, geometry, anchor, *, audit=None, slot_point=None, socket_child=False):
    if anchor is None:
        return "not-applicable", None
    data = {"pid": pid, "title": title, "anchor": anchor,
            "bounds": [geometry[k] for k in ("x", "y", "width", "height")]}
    if slot_point is not None:
        data["originalSlotPoint"] = slot_point
        if socket_child is True and anchor in {"671-03", "671-09", "671-11", "671-19"}:
            data["socketChild"] = True
    try:
        out = subprocess.run(["/usr/bin/python3", "-I", str(Path(__file__).with_name("browser_x11_atspi.py"))],
                             input=json.dumps(data).encode("ascii"), stdout=subprocess.PIPE,
                             stderr=subprocess.DEVNULL, timeout=7, check=False)
    except subprocess.TimeoutExpired:
        raise StepError("browser_site_click: owned X11 link observer unavailable (timeout)") from None
    except OSError:
        raise StepError("browser_site_click: owned X11 link observer unavailable (launch)") from None
    if out.returncode:
        category = "signal" if out.returncode < 0 else "exit"
        raise StepError(f"browser_site_click: owned X11 link observer unavailable ({category}:{abs(out.returncode)})")
    # The owned helper emits one short ASCII object. Never recover by selecting a
    # plausible-looking line out of chatter or use a diagnostic as a coordinate.
    if not isinstance(out.stdout, bytes) or not 1 <= len(out.stdout) <= 192:
        raise StepError("browser_site_click: owned X11 link observer unavailable (reply-size)")
    try:
        reply = json.loads(out.stdout.decode("ascii"), object_pairs_hook=_unique_fields)
    except (UnicodeError, ValueError):
        raise StepError("browser_site_click: owned X11 link observer unavailable (reply-format)") from None
    if not isinstance(reply, dict):
        raise StepError("browser_site_click: invalid original X11 observation")
    state = reply.get("state")
    if not isinstance(state,str):
        raise StepError("browser_site_click: invalid original X11 observation")
    publication = None
    if "publication" in reply:
        publication = reply.pop("publication")
        absent = {"active-window-absent","collection-api-absent","web-document-absent",
                  "collection-unpublished","partial-collection","fixed-link-absent"}
        ends = {"not-exposed":absent,"no-provider":{"owned-app-absent"},"exact":{"exact"}}
        if (not isinstance(publication,dict) or set(publication)!={"first","last","reads"}
                or not isinstance(publication["first"],str) or publication["first"] not in absent|{"owned-app-absent","exact"}
                or not isinstance(publication["last"],str) or publication["last"] not in ends.get(state,set())
                or type(publication["reads"]) is not int or not 1<=publication["reads"]<=4
                or (publication["reads"]==1 and publication["first"]!=publication["last"])
                or (publication["reads"]>1 and publication["last"] in
                    {"owned-app-absent","active-window-absent","collection-api-absent"})
                or (publication["reads"]>1 and publication["first"] not in
                    {"web-document-absent","collection-unpublished","partial-collection","fixed-link-absent"})):
            raise StepError("browser_site_click: invalid bounded X11 publication observation")
    via_slot = "originalSlotDocument" in reply
    socket_hit = "socketChild" in reply
    if socket_hit and (reply.pop("socketChild") is not True or not via_slot or data.get("socketChild") is not True):
        raise StepError("browser_site_click: unverifiable original socket child observation")
    if via_slot:
        if (reply.pop("originalSlotDocument") is not True or state != "exact" or slot_point is None
                or publication != {"first":"web-document-absent","last":"exact","reads":4}):
            raise StepError("browser_site_click: invalid original slot document observation")
    if state in {"not-exposed", "no-provider"} and set(reply) == {"state"}:
        if publication is not None and audit is not None:
            audit["native_anchor_publication"]=publication
        return state, None
    if state != "exact" or set(reply) != {"state", "x", "y"} or any(type(reply[k]) is not int for k in ("x", "y")):
        raise StepError("browser_site_click: original X11 link ambiguous, obscured or unverified")
    x, y = reply["x"], reply["y"]
    left, top, width, height = data["bounds"]
    if not (left <= x < left+width and top <= y < top+height):
        raise StepError("browser_site_click: observed X11 anchor escaped its window")
    if via_slot:
        left, top, width, height = slot_point[:4]
        if not (left <= x < left+width and top <= y < top+height):
            raise StepError("browser_site_click: observed X11 anchor escaped its document slot")
        if audit is not None:
            if socket_hit:
                audit["native_anchor_original_socket_child"] = True
            audit["native_anchor_original_slot_document"] = True
    if publication is not None and audit is not None:
        audit["native_anchor_publication"]=publication
    return state, (x, y)


def confirm(first, current):
    if first[0] == "exact" and current != first:
        raise StepError("browser_site_click: original X11 link changed before input")
