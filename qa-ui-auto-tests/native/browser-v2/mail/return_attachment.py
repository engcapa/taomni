"""Attended continuation for TC-BV2-OFFLINE-MAIL-001, after human approval.

This file cannot launch an application, request a Mail preview, or answer a
dialog. An attended native harness may call continue_after_approval with
the original case's live NativeStepContext and approved preview visible.
No continuation result is evidence of the human's choice or the signature.
"""
from __future__ import annotations

import hashlib
import os
from pathlib import Path
import platform
import re
import stat
import tempfile
import time

from qa_ui_auto.fixtures.file_open_files import MAIL_REPORT, MAIL_REPORT_CASE
from qa_ui_auto.steps import StepError

DIGEST = hashlib.sha256(MAIL_REPORT).hexdigest()
PREVIEW = '[data-testid="html-preview"][data-local-source="mail-attachment"][data-loaded="true"]'
CARD = '[data-testid="html-needs-open"]'
OPEN = '[data-testid="html-needs-open-open"]'
TAB = '[data-testid="html-document-tab"][data-active="true"]'
SOURCE = '[data-testid="html-source"] .cm-content'
NAME = "attended-mail-report"


def tabs(detached: bool, phase: str) -> dict:
    return {"assert_browser_tabs": {
        "count": 1, "kinds": ["local"], "phases": [phase], "surface_detached": detached,
        "active_title_contains": "report.htm", "same_ids_as": NAME, "same_active_as": NAME,
    }}


def waiting(detached: bool) -> list[dict]:
    return [
        {"wait_for": CARD},
        tabs(detached, "pending"),
        {"assert_count": {
            "selector": '[data-testid="html-frame"], [data-testid="html-source"], [data-testid="html-preview"]',
            "equal": 0,
        }},
        {"assert_enabled": OPEN},
        {"observe_copy": "pending"},
        {"assert_no_runtime_errors": None},
    ]


def preview(detached: bool, *, first: bool = False) -> list[dict]:
    return [
        {"wait_for": {"selector": PREVIEW, "timeout_sec": 30}},
        *([{"record_browser_tabs": {"label": NAME}}] if first else []),
        tabs(detached, "ready"),
        {"observe_copy": "ready"},
        {"assert_count": {"selector": CARD + ', [data-testid="html-document-error"]', "equal": 0}},
        {"assert_text": {"selector": '[data-testid="html-readonly-reason"]', "contains": "Mail attachment"}},
        {"assert_attribute": {"selector": '[data-testid="html-read-access"]', "name": "data-scope", "equals": "single"}},
        {"assert_text": {"selector": '[data-testid="html-network-banner"]', "contains": "Page scripts are disabled"}},
        {"assert_no_runtime_errors": None},
    ]


def steps(*, open_child: bool) -> list[dict]:
    """Open the same card on return whether the child read it or left it pending."""
    return [
        *preview(False, first=True),
        {"click": '[data-testid="html-detach-group"]'},
        {"switch_window": {"selector": '[data-testid="html-preview-window"]', "timeout_sec": 60}},
        *waiting(True),
        *([{"click": OPEN}, *preview(True)] if open_child else []),
        {"switch_window": {"selector": '[data-testid="sidebar-rail"]',
                           "close_with": '[data-testid="html-return-to-main"]', "timeout_sec": 60}},
        *waiting(False),
        {"click": OPEN},
        *preview(False),
        {"click": '[data-testid="html-mode-split"]'},
        {"wait_for": SOURCE},
        {"assert_text": {"selector": '[data-testid="html-source"]', "contains": "Read-only IMAP report"}},
        {"assert_attribute": {"selector": SOURCE, "name": "contenteditable", "equals": "false"}},
        {"assert_disabled": '[data-testid="html-save-refresh"]'},
        {"click": '[data-testid="html-refresh"]'},
        *preview(False),
        {"click": TAB + ' [data-testid="html-document-close"]'},
        {"wait_for": {"selector": PREVIEW, "state": "detached"}},
        {"assert_count": {"selector": TAB + ", " + CARD, "equal": 0}},
        {"observe_copy": "closed"},
        {"click": '[data-testid="side-tab-sessions"]'},
        {"click": '[data-testid="ribbon-settings"]'},
        {"wait_for": '[data-testid="settings-panel"]'},
        {"fill": {"selector": '[data-testid="settings-search-input"]', "value": "files and opening"}},
        {"wait_for": '[data-testid="mail-html-permission"][aria-busy="false"]'},
        {"click": '[data-testid="mail-html-refresh"]'},
        {"assert_text": {"selector": '[data-testid="mail-html-refreshed"]', "contains": "Permission refreshed."}},
        {"assert_attribute": {"selector": '[data-testid="mail-html-state"]', "name": "data-state", "equals": "none"}},
        {"assert_disabled": '[data-testid="mail-html-revoke"]'},
        {"assert_no_runtime_errors": None},
    ]


_PROJECTION = """
const tab = document.querySelector('[data-testid="html-document-tab"][data-active="true"]');
const preview = document.querySelector('[data-testid="html-preview"][data-active="true"][data-local-source="mail-attachment"][data-loaded="true"]');
const pending = document.querySelector('[data-testid="html-needs-open-path"]');
if (!tab || Boolean(preview) === Boolean(pending)) return null;
return {id: tab.dataset.tabId, generation: Number(tab.dataset.generation),
        phase: tab.dataset.phase, path: preview ? preview.dataset.localPath : pending.textContent};
"""


def _plain(info) -> bool:
    return not getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT


def file_identity(path: Path) -> tuple[int, int, int]:
    """Read only the exact one-file MIME fixture in a private temporary directory."""
    root = Path(tempfile.gettempdir()).resolve()
    if (path.parent.parent != root or path.name != "report.htm"
            or not re.fullmatch("taomni-viewer-[A-Za-z0-9_-]+", path.parent.name)):
        raise StepError("Expected the registered temporary Mail report")
    try:
        folder = path.parent.lstat()
        if not stat.S_ISDIR(folder.st_mode) or not _plain(folder) or list(path.parent.iterdir()) != [path]:
            raise StepError("Expected one file in an ordinary temporary directory")
        entry = path.lstat()
        if (not stat.S_ISREG(entry.st_mode) or not _plain(entry) or entry.st_nlink != 1
                or entry.st_size != len(MAIL_REPORT) or not entry.st_ino):
            raise StepError("Expected an exclusive temporary report")
        with path.open("rb") as stream:
            if (not os.path.samestat(entry, os.fstat(stream.fileno()))
                    or stream.read(len(MAIL_REPORT) + 1) != MAIL_REPORT
                    or not os.path.samestat(entry, path.lstat())):
                raise StepError("Mail delivery bytes or identity changed")
        return (entry.st_dev, entry.st_ino, entry.st_mtime_ns)
    except OSError:
        raise StepError("Cannot verify the original Mail delivery") from None


class MailCopy:
    def __init__(self):
        self.path = None
        self.identity = None
        self.document = None
        self.generation = 0

    def record(self, item: dict, phase: str) -> None:
        if (not isinstance(item, dict) or not isinstance(item.get("id"), str) or not item["id"]
                or item.get("phase") != phase or phase not in {"pending", "ready"}
                or type(item.get("generation")) is not int or item["generation"] <= self.generation
                or not isinstance(item.get("path"), str)):
            raise StepError("No fresh version of the Mail document")
        path = Path(item["path"])
        if self.path is not None and (path != self.path or self.document != item["id"]):
            raise StepError("Mail document or original temporary path changed")
        identity = file_identity(path)
        if self.identity is not None and identity != self.identity:
            raise StepError("The temporary attachment was replaced or modified")
        self.path, self.identity = path, identity
        self.document, self.generation = item["id"], item["generation"]

    def expired(self) -> bool:
        if self.path is None:
            raise StepError("No observed delivery to retire")
        try:
            self.path.parent.lstat()
        except FileNotFoundError:
            return True
        except OSError:
            raise StepError("Cannot verify Mail temporary directory removal") from None
        return False

    def observe(self, ctx, phase: str) -> None:
        # Reload can resolve the click before the next document is displayed.
        # A stale screen never proves success, even with identical contents.
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            if phase == "closed":
                if self.expired():
                    return
            else:
                item = ctx.session.execute(_PROJECTION)
                if item and item.get("generation") != self.generation:
                    self.record(item, phase)
                    return
            time.sleep(0.1)
        raise StepError("Timed out verifying the Mail handoff or its final cleanup")


def continue_after_approval(ctx, *, open_child: bool) -> None:
    """Run only on the Windows Native session that owns the real IMAP copy."""
    from qa_ui_auto.fixtures.backup_policy import isolated_data_root
    from qa_ui_auto.native_steps import NativeStepContext, run_native_step

    if platform.system() != "Windows" or not isinstance(ctx, NativeStepContext) or type(open_child) is not bool:
        raise ValueError("Expected the attended Windows Native context")
    owner = ctx.fixture_context
    if (owner.dry_run or owner.case_id != MAIL_REPORT_CASE or ctx.case_dir.name != MAIL_REPORT_CASE
            or owner.case_dir != ctx.case_dir or owner.cfg["app"]["mode"] != "native"
            or not {"reset_db", "file_open_mail", "file_open_files"}.issubset(owner.fixtures)
            or owner.values.get("file_open_mail_report_sha") != DIGEST):
        raise ValueError("Expected the original controlled Mail attachment fixture")
    isolated_data_root(owner)
    observation = MailCopy()
    for step in steps(open_child=open_child):
        ((verb, args),) = step.items()
        if verb == "observe_copy":
            observation.observe(ctx, args)
        else:
            run_native_step(ctx, verb, args)
