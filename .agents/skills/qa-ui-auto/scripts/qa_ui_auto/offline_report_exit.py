"""One exact draft decision for the owned Windows or Linux X11 offline report restart case."""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
import platform
import re
import time

from .steps import StepError

CASE_ID = "TC-BV2-OFFLINE-RESTART-001"
MARKER = "BV2_DISCARD_ON_EXIT"
DISCARD = '[data-testid="browser-close-dialog"] [data-testid="browser-close-discard"]'
WINDOW = """return window.__TAURI_INTERNALS__?.metadata?.currentWindow?.label ?? null;"""
OBSERVE = r"""
const [expected, marker] = arguments;
const norm = value => (value || "").replaceAll("\\", "/");
const label = window.__TAURI_INTERNALS__?.metadata?.currentWindow?.label;
const tabs = [...document.querySelectorAll('[data-testid="html-document-tab"]')];
const frames = [...document.querySelectorAll('[data-testid="html-preview"]')];
const tab = tabs[0], preview = frames[0];
const drafts = Object.values(JSON.parse(localStorage.getItem('taomni.viewer.drafts.v1') || '{}'));
const matching = drafts.filter(d => norm(d.path) === expected && d.content?.includes(marker));
const all = [...document.querySelectorAll('[data-testid="browser-close-dialog"]')];
const dialog = all[0];
const meta = dialog?.querySelector('[data-testid="browser-close-meta"]');
const buttons = dialog?.querySelectorAll('[data-testid="browser-close-discard"]');
const button = buttons?.[0];
return {
  label, id: tab?.dataset.tabId, tabs: tabs.length, frames: frames.length,
  active: tab?.dataset.active === "true", dirty: tab?.dataset.dirty === "true",
  report: norm(preview?.dataset.localPath) === expected && preview?.dataset.localSource === "local",
  edited: !!preview?.querySelector('[data-testid="html-source"]')?.textContent.includes(marker),
  draft: matching.length === 1, dialogs: all.length,
  modalCount: document.querySelectorAll('[aria-modal="true"]').length,
  ...(dialog ? {
    intent: meta?.dataset.intent, index: meta?.dataset.index, total: meta?.dataset.total,
    title: dialog.querySelector("h2")?.textContent.trim(),
    samePath: norm(dialog.querySelector('[data-testid="browser-close-path"]')?.textContent) === expected,
    buttonCount: buttons?.length, discard: button?.textContent.trim(),
    visible: !!button?.checkVisibility({checkVisibilityCSS: true, checkOpacity: true}) &&
      button.getBoundingClientRect().width > 0 && button.getBoundingClientRect().height > 0,
    enabled: !!button && !button.disabled && button.getAttribute("aria-disabled") !== "true",
    safeFocus: document.activeElement?.dataset.testid === "browser-close-cancel"
  } : {})
};
"""

# No command, payload, operation ID or path is supplied by the testcase.
# A nonempty, deliberately invalid ID forces the real document check in
# main even if the roster changes. Never try an unguarded exit here.
AUTHORITY = r"""
const [label, id, linux, finish] = arguments;
const api = window.__TAURI_INTERNALS__;
const owner = () => window === top &&
  (/^(tauri:\/\/localhost|https?:\/\/tauri\.localhost)\//.test(location.href) ||
    (linux === true && label === "main" && location.href === "tauri://localhost")) &&
  api?.metadata?.currentWindow?.label === label &&
  document.querySelector('[data-testid="html-document-tab"][data-active="true"][data-dirty="true"]')
    ?.dataset.tabId === id;
const draft = () => localStorage.getItem("taomni.viewer.drafts.v1");
const operationId = "qa-never-issued-operation";
const required = label === "main" ? "browser-exit-stale" : "application-control-denied";
async function check() {
  const before = draft();
  if (!before || !owner()) return null;
  const results = {};
  for (const command of ["exit_app", "restart_app", "plugin_mfa_migrate_and_restart"]) {
    if (!owner() || before !== draft()) return null;
    try {
      await api.invoke(command, command === "plugin_mfa_migrate_and_restart"
        ? {operationId, masterPassword: "", archive: null, signature: null}
        : {operationId});
      return null;
    } catch (reason) {
      if (reason !== required) return {unexpected: command};
      results[command] = reason;
    }
  }
  if (!owner() || before !== draft()) return null;
  const install = "updater_install_on_exit";
  try {
    await api.invoke(install, {operationId, downloadRid: 0});
    return null;
  } catch (reason) {
    const refusal = label === "main" ? "update-resource-unavailable" : "application-control-denied";
    if (reason !== refusal) return {unexpected: install};
    results[install] = reason;
  }
  return {...results, sameDraft: before === draft(), sameOwner: owner()};
}
check().then(finish, () => finish(null));
"""

REQUIRED = {"tabs": 1, "frames": 1, "active": True, "dirty": True, "report": True,
            "edited": True, "draft": True}
DECISION = {"dialogs": 1, "modalCount": 1, "intent": "exit", "index": "0", "total": "1",
            "title": "Save changes before exiting?", "samePath": True, "buttonCount": 1,
            "discard": "Discard changes", "visible": True, "enabled": True, "safeFocus": True}


def _require(condition, message):
    if not condition:
        raise StepError("offline report restart: " + message)


def _matches(data, expected):
    return isinstance(data, dict) and all(
        type(data.get(field)) is type(value) and data[field] == value for field, value in expected.items()
    )


def _select(session, handle):
    session.request("POST", session.endpoint("/window"), {"handle": handle})


class ReportExit:
    def __init__(self, ctx, location):
        fixture = ctx.fixture_context
        from native_application_restart import uses_x11_window_close
        from native_wayland_reports import supported as uses_wayland_report_close
        supported = platform.system() == "Windows" or uses_x11_window_close() or uses_wayland_report_close()
        _require(supported and ctx.session.transport == "tauri-driver"
                 and fixture.case_id == CASE_ID and location in ("main", "detached"),
                 "requires the registered fixture and an owned Windows, X11 or Mutter desktop")
        self.location = location
        self.case_dir = Path(ctx.case_dir)
        root = Path(fixture.values["file_open_root"])
        work = Path(ctx.case_dir).resolve().parent / "platform-workspaces"
        _require(root.resolve() == root and root.parent.parent == work
                 and root.parent.name.startswith(CASE_ID + "-") and root.name.startswith("file-open-"),
                 "unexpected fixture location")
        self.path = root / "report.html"
        self.digest = fixture.values["file_open_html_sha"]
        self.record = {"location": location, "clickAttempted": False}
        self._verify_file()

    def _verify_file(self):
        _require(self.path.resolve() == self.path and self.path.is_file()
                 and self.path.stat().st_nlink == 1 and self.path.stat().st_size < 1024 * 1024
                 and hashlib.sha256(self.path.read_bytes()).hexdigest() == self.digest,
                 "source changed or escaped the fixture")

    def _observe(self, session, script=OBSERVE):
        return session.request("POST", session.endpoint("/execute/sync"), {
            "script": script, "args": [self.path.as_posix(), MARKER],
        })

    def _owned_dirty_report(self, session):
        before = self._observe(session)
        _require(_matches(before, {**REQUIRED, "dialogs": 0, "modalCount": 0})
                 and isinstance(before.get("id"), str) and re.fullmatch("[a-f0-9]{32}", before["id"])
                 and isinstance(before.get("label"), str)
                 and (before["label"] == "main" if self.location == "main" else
                      re.fullmatch("html-preview-[a-f0-9]{32}", before["label"])),
                 "wrong owner, missing draft or pre-existing prompt")
        return before

    def check_authority(self, session):
        before = self._owned_dirty_report(session)
        expected = "browser-exit-stale" if self.location == "main" else "application-control-denied"
        results = session.request("POST", session.endpoint("/execute/async"), {
            "script": AUTHORITY, "args": [before["label"], before["id"], platform.system() == "Linux"],
        })
        invalid = "update-resource-unavailable" if self.location == "main" else expected
        required = {"exit_app": expected, "restart_app": expected, "plugin_mfa_migrate_and_restart": expected,
                    "updater_install_on_exit": invalid, "sameDraft": True, "sameOwner": True}
        _require(_matches(results, required), f"{self.location} failed the lifecycle authority check")
        _require(self._owned_dirty_report(session) == before, "editor changed after denied requests")
        self._verify_file()
        with (self.case_dir / f"lifecycle-authority-{self.location}.json").open("x", encoding="utf-8") as file:
            json.dump({"location": self.location, **required, "sameSource": True}, file, indent=2)

    def prepare(self, session):
        _require(session.execute(WINDOW) == "main", "expected an application close in main")
        self.main = session.request("GET", session.endpoint("/window"))
        self.target = self.main
        if self.location == "detached":
            targets = []
            try:
                for handle in session.request("GET", session.endpoint("/window/handles")):
                    if handle == self.main:
                        continue
                    _select(session, handle)
                    if re.fullmatch(r"html-preview-[a-f0-9]{32}", session.execute(WINDOW) or ""):
                        targets.append(handle)
                _require(len(targets) == 1, "expected one detached HTML window")
                self.target = targets[0]
            finally:
                _select(session, self.main)
        try:
            if self.target != self.main:
                _select(session, self.target)
            self.record["before"] = self._owned_dirty_report(session)
        finally:
            if self.target != self.main:
                _select(session, self.main)

    def decide(self, session, timeout):
        before = self.record["before"]
        _require(not self.record["clickAttempted"], "will not repeat an uncertain discard")
        try:
            if self.target != self.main:
                _select(session, self.target)
            end = time.monotonic() + timeout
            while time.monotonic() < end:
                if session.deadline:
                    session.deadline.remaining()
                current = self._observe(session)
                _require(_matches(current, {**REQUIRED, "label": before["label"], "id": before["id"]}),
                         "reviewed source or recovery draft changed")
                if current["dialogs"]:
                    self.record["review"] = current
                    _require(_matches(current, DECISION), "unexpected decision or button state")
                    self._verify_file()
                    self.record["clickAttempted"] = True
                    session.click(DISCARD)
                    self.record["clickReturned"] = True
                    return
                time.sleep(.05)
            raise StepError("offline report restart: missing new document review")
        finally:
            if self.target != self.main:
                _select(session, self.main)

    def verify_pending(self, session):
        # The application confirmation is the last reversible point. Observe
        # the exact saved draft in shared storage before accepting it once.
        present = self._observe(session, r"""
          const [path, marker] = arguments;
          const drafts = Object.values(JSON.parse(localStorage.getItem('taomni.viewer.drafts.v1') || '{}'));
          return window.__TAURI_INTERNALS__?.metadata?.currentWindow?.label === "main" &&
            !document.querySelector('[data-testid="browser-close-dialog"]') &&
            drafts.filter(d => d.path?.replaceAll("\\", "/") === path && d.content?.includes(marker)).length === 1;
        """)
        self._verify_file()
        _require(present is True and self.record.get("clickReturned"), "draft lost before application approval")
        self.record["retainedBeforeConfirmation"] = True
