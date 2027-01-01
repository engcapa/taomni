"""Cross-mode browser tab-set snapshots for transfer/merge/close QA cases.

``record_browser_tabs`` stores the ordered logical tab set of the active window
(id, kind, phase, active, pinned, title and raw data-* attributes) in
``browser-tab-snapshots.jsonl``. ``assert_browser_tabs`` polls the same DOM
projection, applies explicit ordering/identity assertions (including ID
preservation against an earlier snapshot) and records the result.

These are DOM observations of the shell chrome, not native page-content
evidence: browser mode reads the stub window DOM while native mode reads the
real WebView shell DOM through the owned driver. Origin request counts and host
file bytes remain separate observers.
"""
from __future__ import annotations

import json
import time
from pathlib import Path
from typing import Any

from .steps import StepError

TABS_JS = r"""
(() => {
  const strip = document.querySelector('[data-testid="browser-tab-strip"], [data-testid="bv2-tab-strip"], [data-testid="html-document-tabs"]');
  const detached = document.querySelector('[data-testid="browser-window"], [data-testid="html-preview-window"]')
    || document.querySelector('[data-testid="bv2-workbench"]')?.closest('[data-testid="plugin-detached-window"]');
  const workspace = document.querySelector('[data-testid="browser-workspace"], [data-testid="bv2-workbench"], [data-testid="html-document-workspace"]');
  // Keep every surface in DOM order. Falling back to just one of them could
  // hide a duplicate owner when a migration accidentally mounts both.
  const rows = Array.from(document.querySelectorAll('[data-testid="browser-tab"], [data-testid="bv2-document-tab"], [data-testid="html-document-tab"]'));
  return {
    surface: {
      detached: !!detached,
      windowId: detached ? (detached.getAttribute('data-window-id') || '') : '',
      windowKind: strip?.matches('[data-testid="bv2-tab-strip"]')
        ? (detached ? 'detached' : 'main') : strip?.getAttribute('data-window-kind') || '',
      workspace: !!workspace,
      workspaceStatus: workspace ? (workspace.getAttribute('data-status') || '') : '',
    },
    tabs: rows.map((el, index) => {
      const titleEl = el.querySelector('[data-testid="browser-tab-title"], .tb-tab-label bdi, .tb-tab-label span[dir="auto"], [data-testid="html-document-title"]');
      const dataset = {};
      for (const [key, value] of Object.entries(el.dataset || {})) {
        dataset[key] = value == null ? '' : String(value);
      }
      return {
        index,
        id: el.getAttribute('data-tab-id') || el.id || '',
        kind: el.getAttribute('data-kind') || '',
        phase: el.getAttribute('data-phase') || '',
        active: el.getAttribute('data-active') === 'true',
        pinned: el.getAttribute('data-pinned') === 'true',
        title: ((titleEl ? titleEl.textContent : '') || '').trim(),
        dataset,
      };
    }),
  };
})()
"""

RECORD_KEYS = {"label", "note"}
ASSERT_KEYS = {
    "label", "count", "kinds", "phases", "phase_counts", "kind_counts",
    "active_index", "active_kind", "active_title_contains", "unique_ids",
    "same_ids_as", "preserve_ids_from", "same_active_as", "surface_detached", "timeout_sec",
}


def _snapshot_log(ctx: Any) -> Path:
    return Path(ctx.case_dir) / "browser-tab-snapshots.jsonl"


def _append(ctx: Any, receipt: dict) -> None:
    with _snapshot_log(ctx).open("a", encoding="utf-8") as stream:
        stream.write(json.dumps(receipt, ensure_ascii=False) + "\n")


def _read_snapshots(ctx: Any) -> list[dict]:
    path = _snapshot_log(ctx)
    if not path.exists():
        return []
    snapshots: list[dict] = []
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        if not line.strip():
            continue
        try:
            value = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(value, dict) and isinstance(value.get("tabs"), list):
            snapshots.append(value)
    return snapshots


def _prior_tabs(ctx: Any, label: str) -> list[dict]:
    matches = [entry for entry in _read_snapshots(ctx) if entry.get("label") == label]
    if not matches:
        raise StepError(f"browser tab snapshot label {label!r} was never recorded")
    tabs = matches[-1].get("tabs")
    if not isinstance(tabs, list):
        raise StepError(f"browser tab snapshot label {label!r} has no tab list")
    return tabs


def _read_browser(ctx: Any) -> dict:
    value = ctx.page.evaluate(f"() => ({TABS_JS})")  # type: ignore[attr-defined]
    return _normalize(value)


def _read_native(ctx: Any) -> dict:
    value = ctx.session.execute("return (" + TABS_JS.strip() + ");")
    return _normalize(value)


def _normalize(value: Any) -> dict:
    if not isinstance(value, dict) or not isinstance(value.get("tabs"), list):
        raise StepError(f"browser tab observation returned an unexpected shape: {value!r}")
    surface = value.get("surface")
    tabs: list[dict] = []
    for index, raw in enumerate(value["tabs"]):
        if not isinstance(raw, dict):
            raise StepError(f"browser tab observation returned a non-object tab: {raw!r}")
        tabs.append({
            "index": index,
            "id": str(raw.get("id") or ""),
            "kind": str(raw.get("kind") or ""),
            "phase": str(raw.get("phase") or ""),
            "active": raw.get("active") is True,
            "pinned": raw.get("pinned") is True,
            "title": str(raw.get("title") or ""),
            "dataset": raw.get("dataset") if isinstance(raw.get("dataset"), dict) else {},
        })
    return {"surface": surface if isinstance(surface, dict) else {}, "tabs": tabs}


def _validate_record(args: Any) -> dict:
    if not isinstance(args, dict):
        raise StepError("record_browser_tabs: expected {label, note?}")
    extra = set(args) - RECORD_KEYS
    if extra:
        raise StepError(f"record_browser_tabs: unsupported argument(s): {sorted(extra)}")
    label = args.get("label")
    if not isinstance(label, str) or not label.strip():
        raise StepError("record_browser_tabs: label must be a non-empty string")
    if "note" in args and not isinstance(args["note"], str):
        raise StepError("record_browser_tabs: note must be a string")
    return args


def _validate_assert(args: Any) -> dict:
    if not isinstance(args, dict):
        raise StepError("assert_browser_tabs: expected a mapping")
    extra = set(args) - ASSERT_KEYS
    if extra:
        raise StepError(f"assert_browser_tabs: unsupported argument(s): {sorted(extra)}")
    if "label" in args and (not isinstance(args["label"], str) or not args["label"].strip()):
        raise StepError("assert_browser_tabs: label must be a non-empty string")
    conditions = {
        "count", "kinds", "phases", "phase_counts", "kind_counts",
        "active_index", "active_kind", "active_title_contains", "unique_ids",
        "same_ids_as", "preserve_ids_from", "same_active_as", "surface_detached",
    }
    if not any(key in args for key in conditions):
        raise StepError("assert_browser_tabs: requires at least one assertion condition")
    count = args.get("count")
    if count is not None and (type(count) is not int or count < 0):
        raise StepError("assert_browser_tabs: count must be a non-negative integer")
    for name in ("kinds", "phases"):
        if name in args and (
            not isinstance(args[name], list)
            or not all(isinstance(item, str) and item for item in args[name])
        ):
            raise StepError(f"assert_browser_tabs: {name} must be a list of non-empty strings")
    for name in ("phase_counts", "kind_counts"):
        if name in args and (
            not isinstance(args[name], dict)
            or not all(isinstance(key, str) and type(value) is int and value >= 0 for key, value in args[name].items())
        ):
            raise StepError(f"assert_browser_tabs: {name} must map names to non-negative integers")
    if "active_index" in args and type(args["active_index"]) is not int:
        raise StepError("assert_browser_tabs: active_index must be an integer")
    for name in ("active_kind", "active_title_contains", "same_ids_as", "preserve_ids_from", "same_active_as"):
        if name in args and (not isinstance(args[name], str) or not args[name]):
            raise StepError(f"assert_browser_tabs: {name} must be a non-empty string")
    if "unique_ids" in args and not isinstance(args["unique_ids"], bool):
        raise StepError("assert_browser_tabs: unique_ids must be a boolean")
    if "surface_detached" in args and not isinstance(args["surface_detached"], bool):
        raise StepError("assert_browser_tabs: surface_detached must be a boolean")
    timeout = args.get("timeout_sec", 15)
    if type(timeout) not in (int, float) or timeout <= 0:
        raise StepError("assert_browser_tabs: timeout_sec must be positive")
    return args


def _check(snapshot: dict, args: dict, prior: dict[str, list[dict]]) -> list[str]:
    tabs = snapshot["tabs"]
    ids = [tab["id"] for tab in tabs]
    errors: list[str] = []
    if "count" in args and len(tabs) != args["count"]:
        errors.append(f"expected exactly {args['count']} tabs, observed {len(tabs)}")
    if "kinds" in args and [tab["kind"] for tab in tabs] != args["kinds"]:
        errors.append(f"expected kinds {args['kinds']!r}, observed {[tab['kind'] for tab in tabs]!r}")
    if "phases" in args and [tab["phase"] for tab in tabs] != args["phases"]:
        errors.append(f"expected phases {args['phases']!r}, observed {[tab['phase'] for tab in tabs]!r}")
    for field, key in (("phase", "phase_counts"), ("kind", "kind_counts")):
        if key in args:
            observed = {name: sum(1 for tab in tabs if tab[field] == name) for name in args[key]}
            if observed != args[key]:
                errors.append(f"expected {key} {args[key]!r}, observed {observed!r}")
    if args.get("unique_ids"):
        if any(not tab_id for tab_id in ids):
            errors.append("every tab must expose a non-empty data-tab-id")
        if len(set(ids)) != len(ids):
            errors.append(f"tab ids are not unique: {ids!r}")
    same_label = args.get("same_ids_as")
    if same_label is not None:
        expected_ids = [tab["id"] for tab in prior[same_label]]
        if ids != expected_ids:
            errors.append(f"tab ids/order differ from snapshot {same_label!r}: expected {expected_ids!r}, observed {ids!r}")
    prior_label = args.get("preserve_ids_from")
    if prior_label is not None:
        expected_ids = [tab["id"] for tab in prior[prior_label]]
        position = 0
        for expected in expected_ids:
            try:
                position = ids.index(expected, position) + 1
            except ValueError:
                errors.append(
                    f"snapshot {prior_label!r} tab ids are not preserved in order: missing {expected!r} in {ids!r}"
                )
                break
    active = [index for index, tab in enumerate(tabs) if tab["active"]]
    same_active_label = args.get("same_active_as")
    if same_active_label is not None:
        prior_active = [tab["id"] for tab in prior[same_active_label] if tab.get("active")]
        current_active = [tabs[index]["id"] for index in active]
        if len(prior_active) != 1 or current_active != prior_active:
            errors.append(
                f"active tab differs from snapshot {same_active_label!r}: expected {prior_active!r}, observed {current_active!r}"
            )
    if "active_index" in args:
        index = args["active_index"]
        if index < 0:
            index += len(tabs)
        if not (0 <= index < len(tabs)) or active != [index]:
            errors.append(f"expected exactly active tab index {args['active_index']} (0-based), observed active indexes {active!r}")
    if "active_kind" in args:
        if len(active) != 1 or tabs[active[0]]["kind"] != args["active_kind"]:
            observed = [tabs[index]["kind"] for index in active]
            errors.append(f"expected one active {args['active_kind']!r} tab, observed active kinds {observed!r}")
    if "active_title_contains" in args:
        if len(active) != 1 or args["active_title_contains"] not in tabs[active[0]]["title"]:
            observed = [tabs[index]["title"] for index in active]
            errors.append(
                f"expected one active tab whose title contains {args['active_title_contains']!r}, observed {observed!r}"
            )
    if "surface_detached" in args and bool(snapshot["surface"].get("detached")) is not args["surface_detached"]:
        errors.append(f"expected detached surface={args['surface_detached']}, observed {snapshot['surface']!r}")
    return errors


def run_record(ctx: Any, args: Any, *, read: Any, mode: str) -> str:
    args = _validate_record(args)
    if getattr(ctx, "dry_run", False):
        return f"dry-run: browser tab snapshot {args['label']!r} not observed"
    snapshot = read(ctx)
    receipt = {
        "verb": "record_browser_tabs", "mode": mode, "label": args["label"],
        "note": args.get("note"), "recorded_at_unix_ms": round(time.time() * 1000),
        "surface": snapshot["surface"], "tabs": snapshot["tabs"],
    }
    _append(ctx, receipt)
    ids = [tab["id"] for tab in snapshot["tabs"]]
    return f"recorded {len(ids)} browser tab(s) as {args['label']!r}: {ids}"


def run_assert(ctx: Any, args: Any, *, read: Any, mode: str) -> str:
    args = _validate_assert(args)
    if getattr(ctx, "dry_run", False):
        return "dry-run: browser tab set not observed"
    prior: dict[str, list[dict]] = {}
    for key in ("same_ids_as", "preserve_ids_from", "same_active_as"):
        label = args.get(key)
        if label is not None and label not in prior:
            prior[label] = _prior_tabs(ctx, label)
    label = args.get("label")
    deadline = time.monotonic() + float(args.get("timeout_sec", 15))
    last_errors: list[str] = []
    last_snapshot: dict | None = None
    while True:
        try:
            last_snapshot = read(ctx)
        except StepError:
            raise
        last_errors = _check(last_snapshot, args, prior)
        if not last_errors:
            break
        if time.monotonic() >= deadline:
            receipt = {
                "verb": "assert_browser_tabs", "mode": mode, "label": label, "passed": False,
                "args": args, "errors": last_errors, "surface": last_snapshot["surface"],
                "tabs": last_snapshot["tabs"],
            }
            _append(ctx, receipt)
            raise StepError(
                "assert_browser_tabs failed: " + "; ".join(last_errors)
                + f"; observed tabs={[(tab['id'], tab['kind'], tab['phase'], tab['active'], tab['title']) for tab in last_snapshot['tabs']]!r}"
            )
        time.sleep(0.12)
    receipt = {
        "verb": "assert_browser_tabs", "mode": mode, "label": label, "passed": True,
        "args": args, "surface": last_snapshot["surface"], "tabs": last_snapshot["tabs"],
    }
    _append(ctx, receipt)
    ids = [tab["id"] for tab in last_snapshot["tabs"]]
    return f"browser tab set matched {len(ids)} tab(s): {ids}"


def browser_record(ctx: Any, args: Any) -> str:
    return run_record(ctx, args, read=_read_browser, mode="browser")


def browser_assert(ctx: Any, args: Any) -> str:
    return run_assert(ctx, args, read=_read_browser, mode="browser")


def native_record(ctx: Any, args: Any) -> str:
    return run_record(ctx, args, read=_read_native, mode="native")


def native_assert(ctx: Any, args: Any) -> str:
    return run_assert(ctx, args, read=_read_native, mode="native")
