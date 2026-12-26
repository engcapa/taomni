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
import time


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


def original_socket_child(a, socket, slot):
    """The WebKitGTK root is a single-child FILLER; it cannot hit-test points."""
    if socket.get_role() != getattr(a.Role, "FILLER", None) or list(rect(socket, a)) != slot:
        return "not-socket", None
    count = socket.get_child_count()
    # Never probe a nonexistent index or search multiple plausible children.
    if type(count) is not int:
        return "unusable", None
    if count == 0:
        return "not-published", None
    if count != 1:
        return "unusable", None
    child = socket.get_child_at_index(0)
    if (child is None or child.get_role() != a.Role.DOCUMENT_WEB or child.get_parent() != socket
            or list(rect(child, a)) != slot or not child.get_state_set().contains(a.StateType.SHOWING)):
        return "unusable", None
    return "owned", child


def original_hit_document(a, window, bounds, scope, *, socket_witness=None):
    """Read the same point once per ancestor, not another window or nearby pixels."""
    if not isinstance(scope, list) or len(scope) != 6 or any(type(n) is not int for n in scope):
        return "unusable", None
    slot, (x, y) = scope[:4], scope[4:]
    if (not contains(slot, x, y) or not contains(bounds, slot[0], slot[1])
            or not contains(bounds, slot[0]+slot[2]-1, slot[1]+slot[3]-1)
            or not contains(rect(window, a), x, y)):
        return "unusable", None
    current = window
    checked_socket = False
    for _ in range(32):
        below = a.Component.get_accessible_at_point(current, x, y, a.CoordType.SCREEN)
        if below is None or below == current:
            return "absent", None
        parent = below
        within_current = False
        docs = []
        for _ in range(33):
            if parent is None:
                break
            within_current |= parent == current
            if parent == window:
                break
            if parent.get_role() == a.Role.DOCUMENT_WEB:
                docs.append(parent)
            parent = parent.get_parent()
        if parent != window or not within_current or len(docs) > 1:
            return "unusable", None
        if docs:
            doc = docs[0]
            # The shell's full-window document and a nested/different web area
            # are not the original, independently measured native content slot.
            if (list(rect(doc, a)) != slot or not doc.get_state_set().contains(a.StateType.SHOWING)):
                return "absent", None
            return "owned", doc
        # Only a component actually returned under the original point with
        # checked ownership can be a bridge. The container alone is not a hit
        # on a link and never supplies a coordinate. Do not clear any caches.
        if socket_witness is not None and not checked_socket:
            stage, child = original_socket_child(a, below, slot)
            checked_socket = stage != "not-socket"
            if stage == "unusable":
                return "unusable", None
            if child is not None:
                socket_witness.append(below)
                return "owned", child
        current = below
    return "unusable", None


def same_webkit_socket(a, socket, reverse, scroll):
    # AT-SPI may wrap the same embedded WebKit object twice when crossing
    # providers. Bind both directions by process, object path, owner and child.
    path = getattr(socket, "path", None)
    return (reverse is not None and isinstance(path, str)
            and path.startswith("/org/a11y/webkit/accessible/")
            and path == getattr(reverse, "path", None)
            and socket.get_process_id() == reverse.get_process_id() == scroll.get_process_id() > 1
            and reverse.get_role() == a.Role.FILLER and rect(reverse, a) == rect(socket, a)
            and reverse.get_parent() == socket.get_parent()
            and reverse.get_child_count() == 1 and reverse.get_child_at_index(0) == scroll)


def overlay_document_hit(a, window, panel, below, bounds, link, x, y):
    """GTK3 enumerates GtkOverlay's base box before its overlaid GtkFixed.

    Require the exact two-layer layout from linux/state.rs, a single site
    view, and a fresh hit on the same link through its own WebKit document.
    Never search siblings for another plausible target.
    """
    if (panel.get_role() != getattr(a.Role, "PANEL", None)
            or panel.get_parent() != window or window.get_child_count() != 1
            or panel.get_child_count() != 2 or below != panel.get_child_at_index(0)
            or below is None or below.get_role() != a.Role.FILLER
            or list(rect(panel, a)) != bounds or list(rect(below, a)) != bounds):
        return False
    parent = panel
    slot = None
    for index, role in enumerate((a.Role.PANEL, a.Role.FILLER, a.Role.FILLER,
                                  a.Role.SCROLL_PANE, a.Role.DOCUMENT_WEB)):
        if index and parent.get_child_count() != 1:
            return False
        child = parent.get_child_at_index(0 if index else 1)
        if child is None or child.get_role() != role:
            return False
        reverse = child.get_parent()
        if reverse != parent and not (index == 3 and same_webkit_socket(a, parent, reverse, child)):
            return False
        box = list(rect(child, a))
        if index < 2 and box != bounds:
            return False
        if index == 2:
            slot = box
            if (not contains(box, x, y) or box == bounds
                    or not contains(bounds, box[0], box[1])
                    or not contains(bounds, box[0]+box[2]-1, box[1]+box[3]-1)):
                return False
        if index >= 2 and box != slot:
            return False
        parent = child
    return (link.get_parent() == parent and parent.get_state_set().contains(a.StateType.SHOWING)
            and a.Component.get_accessible_at_point(parent, x, y, a.CoordType.SCREEN) == link)


def observe(a, pid, title, bounds, anchor, *, detail=None, hit_scope=None, socket_child=False):
    def absent(stage, state="not-exposed"):
        if detail is not None:
            detail["stage"]=stage
        return {"state":state}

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
        return absent("owned-app-absent", "no-provider")
    if len(apps) != 1:
        return {"state": "ambiguous"}
    windows = [n for n in children(apps[0]) if n.get_role() in (a.Role.FRAME, a.Role.WINDOW)
               and n.get_state_set().contains(a.StateType.ACTIVE)
               and n.get_state_set().contains(a.StateType.SHOWING) and n.get_name() == title]
    if not windows:
        return absent("active-window-absent")
    if len(windows) != 1:
        return {"state": "ambiguous"}
    window = windows[0]
    if detail is not None:
        # Process-local accessible objects only. They cannot cross the wire.
        detail["window"]=window
        detail["documents"]=[]
    # A WebKit document may be an embedded accessibility provider; only follow
    # descendants of this owned active window. Never search another application.
    # WebKitGTK's AccessibleId is the engine's numeric AX object ID. Only
    # its 'id' collection attribute denotes the HTML id of our fixed fixture.
    # Ask each owned document's provider to match this one exact id and role;
    # never read an element's attribute dictionary, name, action or URL.
    if not all(hasattr(a, n) for n in ("MatchRule", "StateSet", "CollectionMatchType", "CollectionSortOrder")):
        return absent("collection-api-absent")
    rule = controlled_link_rule(a, anchor)
    queue = deque([(window, 0)])
    found = []
    remaining, documents, collections, missing = 2048, 0, 0, False
    point_document = None
    point_socket = []
    while queue:
        node, depth = queue.popleft()
        remaining -= 1
        if remaining < 0 or depth > 32:
            return {"state": "unusable"}
        role = node.get_role()
        if role == a.Role.DOCUMENT_WEB:
            if detail is not None:
                detail["documents"].append(node)
            documents += 1
            if documents > 32:
                return {"state": "unusable"}
            getter = getattr(node, "get_collection_iface", None)
            collection = getter() if callable(getter) else None
            if collection is None:
                missing = True
            else:
                collections += 1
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
        if not queue and not documents and hit_scope is not None and point_document is None:
            stage, point_document = original_hit_document(
                a, window, bounds, hit_scope, socket_witness=point_socket if socket_child else None)
            if stage == "unusable":
                return {"state": "unusable"}
            if point_document is not None:
                queue.append((point_document, 1))
    if found and missing:
        return {"state": "unusable"}
    if not found:
        if not documents:
            return absent("web-document-absent")
        if not collections:
            return absent("collection-unpublished")
        return absent("partial-collection" if missing else "fixed-link-absent")
    if len(found) != 1:
        return {"state": "ambiguous"}
    node = found[0]
    if not node.get_state_set().contains(a.StateType.SHOWING):
        return {"state": "unusable"}
    r = rect(node, a)
    x, y = r[0]+r[2]//2, r[1]+r[3]//2
    if point_document is not None:
        if not contains(hit_scope[:4], x, y):
            return {"state": "unusable"}
        if detail is not None:
            detail["point_document"] = True
    if not contains(r, x, y) or not contains(bounds, x, y) or not contains(rect(window, a), x, y):
        return {"state": "unusable"}
    crossed_socket = False
    def exact():
        if point_socket:
            if not crossed_socket:
                stage, document = original_socket_child(a, point_socket[0], hit_scope[:4])
                if stage != "owned" or document != point_document:
                    return {"state": "unusable"}
            if detail is not None:
                detail["socket_child"] = True
        return {"state": "exact", "x": x, "y": y}

    hit = window
    for _ in range(32):
        if hit == node:
            return exact()
        if point_socket and hit == point_socket[0]:
            # The WINDOW must independently return the same original component
            # at the measured link center; an overlay or replacement cannot be
            # skipped. Ask only its same, still-visible document for the hit.
            if crossed_socket:
                return {"state": "occluded"}
            crossed_socket = True
            stage, document = original_socket_child(a, hit, hit_scope[:4])
            if stage != "owned" or document != point_document:
                return {"state": "unusable"}
            hit = document
        below = a.Component.get_accessible_at_point(hit, x, y, a.CoordType.SCREEN)
        if not point_socket and overlay_document_hit(a, window, hit, below, bounds, node, x, y):
            return exact()
        if below is None or below == hit:
            break
        # Some providers return the deepest text child, others only a panel.
        ancestor = below
        for _ in range(32):
            if ancestor == node:
                return exact()
            if ancestor is None or ancestor == window:
                break
            ancestor = ancestor.get_parent()
        hit = below
    return {"state": "occluded"}


_PENDING_ORIGINAL = {"web-document-absent", "collection-unpublished", "partial-collection", "fixed-link-absent"}


def observe_publication(a, data, advance, *, now=time.monotonic):
    """Observe the same PID/title/frame/fixture ID. Never activate or deliver input."""
    end=now()+.75
    first=None
    original_window=None
    seen_documents=[]
    for n in range(1,5):
        detail={}
        # Give the original enumerable document every earlier chance to publish.
        scope = data.get("originalSlotPoint") if n == 4 and first == "web-document-absent" else None
        permit_socket = (scope is not None and data.get("socketChild") is True
                         and data["anchor"] in {"671-03", "671-09", "671-11", "671-19"})
        result=observe(a,data["pid"],data["title"],data["bounds"],data["anchor"],detail=detail,
                       hit_scope=scope, socket_child=permit_socket)
        state=result["state"]
        window=detail.get("window")
        docs=detail.get("documents",[])
        if n>1 and (window is None or window!=original_window or
                      any(not any(old==item for item in docs) for old in seen_documents)):
            return {"state":"unusable"}  # do not replace a lost owner or document
        if n==1:
            original_window=window
        seen_documents=docs
        if state not in {"not-exposed","no-provider","exact"}:
            return result  # never retry ambiguity, occlusion or an uncertain owner
        stage="exact" if state=="exact" else detail["stage"]
        if first is None:
            first=stage
        left=end-now()
        if state!="not-exposed" or stage not in _PENDING_ORIGINAL or n==4 or left<=0:
            if state == "exact" and detail.get("point_document"):
                result = {**result, "originalSlotDocument": True}
                if detail.get("socket_child"):
                    result["socketChild"] = True
            return {**result,"publication":{"first":first,"last":stage,"reads":n}}
        advance(min(.10,left))


def read_original():
    try:
        import gi
        gi.require_version("Atspi", "2.0")
        from gi.repository import Atspi, GLib
    except (ImportError, ValueError):
        return {"state": "no-provider"}
    # Unknown provider errors never return an element name, PID, title, URL
    # or exception string, and cannot authorize a click on estimated geometry.
    try:
        data = json.load(sys.stdin)
        context=GLib.MainContext.default()
        def advance(seconds):
            time.sleep(seconds)
            # Allow the original toolkit bridge to publish pending accessibility
            # changes. Bound the nonblocking pump even when other events exist.
            for _ in range(8):
                if not context.pending():
                    break
                context.iteration(False)
        result = observe_publication(Atspi, data, advance)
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
