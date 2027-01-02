"""Add the nested route decision to the registered proxy editor contract."""
from __future__ import annotations

import json


def check(entry, step, requirement):
    review = entry.get("route_review")
    if entry["slug"] != "bv2-proxy-editor":
        if review is not None:
            raise ValueError("route_review belongs to the browser proxy editor")
        return
    if (entry.get("modes") != ["browser"] or entry["panel"] != "bv2-proxy-editor"
            or review != {"panel": "bv2-route-review", "cancel": "bv2-route-cancel",
                          "accept": "bv2-route-accept", "error": "bv2-proxy-error"}):
        raise ValueError("Register the browser route review with all four targets")

    def target(key):
        return f'[data-testid="{review.get(key, key)}"]'

    def choose(key):
        return step("click", target(key))

    def field(key, value):
        return step("fill", {"selector": target(key), "value": value})

    def focus(key):
        return step("assert_focus_on", target(key))

    def width(key):
        return step("assert_element_geometry", {
            "selector": target(key), "min_width": 1, "min_height": 1, "viewport_margin": 0,
        })

    resize = step("set_viewport", {"width": 760, "height": 574})
    opening = choose(entry["return_to"])
    form = width(entry["panel"])
    host = field("bv2-proxy-host", "one.proxy.test")
    port = field("bv2-proxy-port", "70000")
    rejected = step("assert_disabled", target("bv2-proxy-save"))
    fix = field("bv2-proxy-port", "8888")
    save = choose("bv2-proxy-save")
    labelled = step("assert_labelledby_text", {"selector": target("panel"), "equals": "Review network change"})
    inside = width("panel")
    cancel = focus("cancel")
    back = step("press", "Shift+Tab")
    confirm = focus("accept")
    escape = step("press", "Escape")
    gone = step("assert_not_visible", target("panel"))
    returned = focus("bv2-proxy-save")
    value = step("assert_attribute", {
        "selector": target("bv2-proxy-host"), "name": "value", "equals": "one.proxy.test",
    })
    requirement("nested-review", "Only the top decision owns focus. Escape returns to the unsaved proxy.",
                ["UI-SEL-01", "UI-FRM-04", "UI-DLG-02", "UI-DLG-04", "UI-DLG-06", "UI-DLG-07"],
                [resize, opening, host, port, fix, save, back, escape],
                [(form, "The editor fits the narrow window."), (rejected, "An out-of-range port prevents saving."),
                 (labelled, "The nested dialog names the decision."), (inside, "The review fits all viewport edges."),
                 (cancel, "The safe action receives initial focus."), (confirm, "Reverse Tab stays inside the review."),
                 (gone, "Escape dismisses only the review."), (returned, "Focus goes back to Save proxy."),
                 (value, "The host draft survives cancellation.")])

    fail = step("seed_storage", {"key": "taomni.preview.tao-browser.compat.v1",
                                 "value": json.dumps({"enabled": True, "failWrite": True}, separators=(",", ":"))})
    retry = choose("bv2-proxy-save")
    commit = choose("accept")
    error = step("assert_text", {"selector": target("error"), "contains": "Could not save"})
    kept = step("assert_attribute", {"selector": target("bv2-proxy-port"), "name": "value", "equals": "8888"})
    discard = choose("bv2-proxy-cancel")
    safe = focus("confirm-dialog-cancel")
    remove = choose("confirm-dialog-confirm")
    closed = step("assert_not_visible", target(entry["panel"]))
    origin = focus(entry["return_to"])
    unchanged = step("assert_text", {"selector": target("bv2-control"), "contains": "Unconfigured"})
    requirement("nested-write-failure", "A failed write keeps both fields editable until explicit discard.",
                ["UI-DLG-10", "UI-FBK-04", "UI-A11Y-01"], [fail, retry, commit, discard, remove],
                [(error, "The form offers recovery after storage failure."), (kept, "The corrected port survives."),
                 (safe, "The discard prompt focuses Keep editing."), (closed, "Discard dismisses the editor."),
                 (origin, "The same Edit proxy button regains focus."), (unchanged, "No endpoint was saved.")])
