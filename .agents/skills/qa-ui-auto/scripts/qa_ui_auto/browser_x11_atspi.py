"""Read only the original fixture link's geometry in one owned active X11 window.

Runs in the system GI interpreter. No accessibility actions, names of page
nodes, page attribute dictionaries, key input or pointer dispatch.
"""
from __future__ import annotations

from collections import deque
import json
import os
import re
import sys


def rect(obj, a):
    r = a.Component.get_extents(obj, a.CoordType.SCREEN)
    return r.x, r.y, r.width, r.height


def contains(r, x, y):
    return r[2] > 0 and r[3] > 0 and r[0] <= x < r[0] + r[2] and r[1] <= y < r[1] + r[3]


def controlled_link_rule(a, anchor):
    # The older supported Ubuntu GI requires non-null StateSet and interface
    # list. Both are empty filters; the exact fixed id and LINK role remain.
    mode = a.CollectionMatchType.ALL
    return a.MatchRule.new(a.StateSet.new([]), mode, {"id": anchor}, mode,
                           [a.Role.LINK], mode, [], mode, False)


def observe(a, pid, title, bounds, anchor):
    if type(pid) is not int or pid <= 0 or not isinstance(title, str) or not title or len(title) > 512:
        return {"state": "unusable"}
    if not isinstance(bounds, list) or len(bounds) != 4 or not all(type(n) is int for n in bounds):
        return {"state": "unusable"}
    if not isinstance(anchor, str) or not re.fullmatch(r"671-(?:0[1-9]|1[0-9]|2[0-5])", anchor):
        return {"state": "unusable"}

    def children(node, limit=512):
        count = node.get_child_count()
        if count < 0 or count > limit:
            raise ValueError("unverified tree")
        return [child for i in range(count) if (child := node.get_child_at_index(i)) is not None]

    apps = [n for n in children(a.get_desktop(0)) if n.get_process_id() == pid]
    if not apps:
        return {"state": "no-provider"}
    if len(apps) != 1:
        return {"state": "ambiguous"}
    windows = [n for n in children(apps[0]) if n.get_role() in (a.Role.FRAME, a.Role.WINDOW)
               and n.get_state_set().contains(a.StateType.ACTIVE)
               and n.get_state_set().contains(a.StateType.SHOWING) and n.get_name() == title]
    if not windows:
        return {"state": "not-exposed"}
    if len(windows) != 1:
        return {"state": "ambiguous"}
    window = windows[0]
    # A WebKit document may be an embedded accessibility provider; only follow
    # descendants of this owned active window. Never search another application.
    # WebKitGTK's AccessibleId is the engine's numeric AX object ID. Only
    # its 'id' collection attribute denotes the HTML id of our fixed fixture.
    # Ask each owned document's provider to match this one exact id and role;
    # never read an element's attribute dictionary, name, action or URL.
    if not all(hasattr(a, n) for n in ("MatchRule", "StateSet", "CollectionMatchType", "CollectionSortOrder")):
        return {"state": "not-exposed"}
    rule = controlled_link_rule(a, anchor)
    queue = deque([(window, 0)])
    found = []
    remaining, documents, missing = 2048, 0, False
    while queue:
        node, depth = queue.popleft()
        remaining -= 1
        if remaining < 0 or depth > 32:
            return {"state": "unusable"}
        role = node.get_role()
        if role == a.Role.DOCUMENT_WEB:
            documents += 1
            if documents > 32:
                return {"state": "unusable"}
            getter = getattr(node, "get_collection_iface", None)
            collection = getter() if callable(getter) else None
            if collection is None:
                missing = True
            else:
                matches = collection.get_matches(rule, a.CollectionSortOrder.CANONICAL, 2, True)
                if not isinstance(matches, (tuple, list)) or len(matches) > 2:
                    return {"state": "unusable"}
                for match in matches:
                    if match is None or match.get_role() != a.Role.LINK:
                        return {"state": "unusable"}
                    # A remote collection may have changed between calls. A
                    # returned object must still descend from that exact
                    # document, and that document from the owned window.
                    ancestor = match
                    in_document = False
                    for _ in range(33):
                        if ancestor is None or ancestor == window:
                            break
                        in_document |= ancestor == node
                        ancestor = ancestor.get_parent()
                    if ancestor != window or not in_document:
                        return {"state": "unusable"}
                    if match not in found:
                        found.append(match)
                        if len(found) > 1:
                            return {"state": "ambiguous"}
        if role != a.Role.LINK:
            queue.extend((child, depth+1) for child in children(node))
    if found and missing:
        return {"state": "unusable"}
    if not found:
        return {"state": "not-exposed"}
    if len(found) != 1:
        return {"state": "ambiguous"}
    node = found[0]
    if not node.get_state_set().contains(a.StateType.SHOWING):
        return {"state": "unusable"}
    r = rect(node, a)
    x, y = r[0]+r[2]//2, r[1]+r[3]//2
    if not contains(r, x, y) or not contains(bounds, x, y) or not contains(rect(window, a), x, y):
        return {"state": "unusable"}
    hit = window
    for _ in range(32):
        if hit == node:
            return {"state": "exact", "x": x, "y": y}
        below = a.Component.get_accessible_at_point(hit, x, y, a.CoordType.SCREEN)
        if below is None or below == hit:
            break
        # Some providers return the deepest text child, others only a panel.
        ancestor = below
        for _ in range(32):
            if ancestor == node:
                return {"state": "exact", "x": x, "y": y}
            if ancestor is None or ancestor == window:
                break
            ancestor = ancestor.get_parent()
        hit = below
    return {"state": "occluded"}


def read_original():
    try:
        import gi
        gi.require_version("Atspi", "2.0")
        from gi.repository import Atspi
    except (ImportError, ValueError):
        return {"state": "no-provider"}
    # Unknown provider errors never return an element name, PID, title, URL
    # or exception string, and cannot authorize a click on estimated geometry.
    try:
        data = json.load(sys.stdin)
        result = observe(Atspi, data["pid"], data["title"], data["bounds"], data["anchor"])
    except Exception:
        result = {"state": "unusable"}
    return result


def write_reply(produce):
    # Standalone child only. Reserve its stdout pipe before native GI/D-Bus
    # starts. Native logs or inherited subprocess stdout must not join a reply.
    with os.fdopen(os.dup(1), "wb") as reply:
        os.dup2(2, 1)
        result = produce()
        reply.write(json.dumps(result, ensure_ascii=True, separators=(",", ":")).encode("ascii") + b"\n")


if __name__ == "__main__":
    write_reply(read_original)
