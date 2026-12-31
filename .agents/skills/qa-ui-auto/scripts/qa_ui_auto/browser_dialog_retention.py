"""Preserve the five online-only focus contracts across the 01G owner change."""
from __future__ import annotations

import hashlib
import json
from pathlib import Path

import yaml

ARCHIVE = "browser-dialogs-v1/registry.yaml"
DIGEST = "69ce840e77192761b1abe1feb3934d95a514758e010fb94f67f030c1b936552e"
RETIRED = {
    "browser-identity", "browser-retire-identity", "browser-search-template",
    "browser-data-clear", "browser-proxy",
}
CORE = {
    "core-quick-link": ("web-link-dialog", "qc-input"),
    "core-web-link-reset": ("confirm-dialog", "web-links-reset"),
    "core-html-preference-reset": ("confirm-dialog", "local-document-reset"),
    "core-html-external-link": ("html-external-dialog", "html-frame"),
    "core-html-draft-close": ("browser-close-dialog", "html-document-close"),
}


def verify(registry: Path, data: dict, generate) -> list[str]:
    """Validate frozen evidence only. It must never enter the current case list."""
    if data.get("retired_browser") != ARCHIVE:
        return ["Missing the pinned Browser V1 dialog review"]
    archived = registry.parent / ARCHIVE
    root = archived.parent.resolve()
    expected = {"registry.yaml", *(f"TC-UIC-DLG-{slug}.testcase.yaml" for slug in RETIRED)}
    if (root != registry.parent.resolve() / "browser-dialogs-v1" or not root.is_dir()
            or {item.name for item in root.iterdir()} != expected):
        return ["The five frozen Browser V1 dialog cases and their registry must stay together"]
    digest = hashlib.sha256()
    for name in sorted(expected, key=str.casefold):
        path = root / name
        if not path.is_file() or path.resolve() != path:
            return [f"Unexpected frozen Browser dialog path: {name}"]
        digest.update(name.encode() + b"\0" + path.read_bytes().replace(b"\r\n", b"\n") + b"\0")
    if digest.hexdigest() != DIGEST:
        return ["Browser V1 dialog evidence changed from the reviewed 36fd55db9 inputs"]
    original = yaml.safe_load(archived.read_text(encoding="utf-8"))
    if set(original["handoff"]) != RETIRED:
        return ["Every historical dialog needs a signed-plugin verification owner"]
    for entry in original["dialogs"]:
        path = root / f"TC-UIC-DLG-{entry['slug']}.testcase.yaml"
        if generate(entry) != yaml.safe_load(path.read_text(encoding="utf-8")):
            return [f"Changed generated focus or geometry coverage for {entry['slug']}"]

    active = {row["slug"]: row for row in data["dialogs"]}
    if RETIRED.intersection(active):
        return ["Core cannot claim pass evidence for retired Browser V1 editors"]
    if active.get("browser-local-proxy", {}).get("return_to") != "local-document-scripts":
        return ["The Core local script confirmation is still an active contract"]
    errors = []
    for slug, (panel, opener) in CORE.items():
        row = active.get(slug, {})
        if (row.get("panel") != panel or row.get("return_to") != opener
                or row.get("modes") != ["browser", "native"] or not row.get("after_cancel")):
            errors.append(f"Missing active Core dialog and cancellation coverage for {slug}")
    return errors


def review_check(entry, opening, step, requirement):
    """Bind the real dialog to the target that triggered it before any navigation."""
    if entry["slug"] not in CORE:
        return
    review = entry.get("review")
    if (not isinstance(review, dict) or set(review) not in ({"field", "equals"}, {"field", "contains"})
            or not all(isinstance(value, str) and value.strip() for value in review.values())):
        raise ValueError(f"{entry['slug']}: expected one explicit review target")
    key = "equals" if "equals" in review else "contains"
    selector = f'[data-testid={json.dumps(review["field"])}]'
    check = step("assert_text_equals" if key == "equals" else "assert_text",
                 {"selector": selector, key: review[key]})
    requirement("review-target", "The current decision identifies its destination, file or reset scope.",
                ["UI-DLG-03"], [opening], [(check, "The dialog displays the expected review target.")])


def cancellation_checks(entry, escape, step, requirement):
    """Append explicit, typed observations after the generator's common focus checks."""
    if "after_cancel" not in entry:
        return
    slug = entry["slug"]
    rows = entry["after_cancel"]
    if slug not in CORE or not isinstance(rows, list) or not rows:
        raise ValueError(f"{slug}: unexpected cancellation sequence")
    actions, checks = [escape], []
    cleanup = []
    for row in rows:
        if not isinstance(row, dict):
            raise ValueError(f"{slug}: invalid cancellation step")
        if set(row) == {"click"} and slug == "core-html-draft-close":
            if not checks or checks[-1][0] <= actions[-1]:
                raise ValueError(f"{slug}: observe the cancellation or the next review before clicking")
            cleanup.append(row["click"])
            actions.append(step("click", row["click"]))
            continue
        verbs = set(row) - {"expect"}
        if not (len(verbs) == 1 and isinstance(row.get("expect"), str) and row["expect"].strip()):
            raise ValueError(f"{slug}: cancellation checks require a single observation and expectation")
        verb, = verbs
        if verb not in {"assert_visible", "assert_count", "assert_items", "assert_text",
                        "assert_system_open", "assert_file_open_bytes", "wait_for"}:
            raise ValueError(f"{slug}: unsupported cancellation observation {verb}")
        checks.append((step(verb, row[verb]), row["expect"]))
    if not checks or checks[-1][0] <= actions[-1] or cleanup != ([
        '[data-testid="html-document-close"]', '[data-testid="browser-close-discard"]',
    ] if slug == "core-html-draft-close" else []):
        raise ValueError(f"{slug}: cancellation must be observed before any scoped draft cleanup")
    rules = ["UI-DLG-04", "UI-DLG-07"]
    if slug == "core-html-draft-close":
        rules.append("UI-DLG-10")
    requirement("cancel-effects", "Escape preserves the reviewed value and leaves the original owner usable.",
                rules, actions, checks)
