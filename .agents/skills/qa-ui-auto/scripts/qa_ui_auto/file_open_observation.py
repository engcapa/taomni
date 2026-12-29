"""Independent fixture/controlled-temp byte assertions, never product viewer reads."""
from __future__ import annotations

import hashlib
import json
import re
import sys
import tempfile
from pathlib import Path
from typing import Any

from .deadline import budget_time as time
from .steps import StepError

READ_VFS = """async (path) => {
  const vfs = await import('/src/stubs/localVfs.ts');
  const missing = (error) => error instanceof Error && error.message === `Not found: ${path}`;
  try { await vfs.vfsStat(path); }
  catch (error) { if (missing(error)) return {exists: false}; throw error; }
  try {
    const bytes = await vfs.vfsReadBytes(path);
    const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
    const sha256 = Array.from(digest, byte => byte.toString(16).padStart(2, "0")).join("");
    return {exists: true, size: bytes.byteLength, sha256};
  } catch (error) {
    // Cleanup can remove the file after stat. "Not a file" also means a directory
    // or damaged record, so only a fresh, exact not-found observation proves absence.
    if (!(error instanceof Error) || error.message !== `Not a file: ${path}`) throw error;
    try { await vfs.vfsStat(path); }
    catch (statError) { if (missing(statError)) return {exists: false}; throw statError; }
    throw error;
  }
}"""


def single_archive_entry(ctx: Any, mode: str, path: str) -> bool:
    if mode == "native":
        root = Path(path).resolve().parent
        return {item.name for item in root.iterdir()} == {"static.htm"}
    return ctx.page.evaluate("""async path => {
      const {vfsList} = await import("/src/stubs/localVfs.ts");
      const files = await vfsList(path.slice(0, path.lastIndexOf("/")), true);
      return files.length === 1 && files[0].name === "static.htm" && files[0].fileType === "file";
    }""", path) is True


def validate(args: Any) -> dict:
    if not isinstance(args, dict) or set(args) - {
        "path", "selector", "remember", "same_path_as", "absent", "equals", "sha256", "timeout_sec",
    }:
        raise StepError("assert_file_open_bytes: expected path/selector/remember with equals, sha256 or absent")
    if "same_path_as" in args and (
        not isinstance(args["same_path_as"], str) or not args["same_path_as"].strip()
        or not args.get("selector") or "path" in args or "absent" in args
    ):
        raise StepError("assert_file_open_bytes: same_path_as needs a live selector and an earlier label")
    if sum(key in args for key in ("equals", "sha256", "absent")) != 1:
        raise StepError("assert_file_open_bytes: one byte postcondition is required")
    if "sha256" in args and not re.fullmatch(r"[a-f0-9]{64}", str(args["sha256"])):
        raise StepError("assert_file_open_bytes: sha256 must be lowercase hex")
    if not args.get("path") and not args.get("selector") and not args.get("remember"):
        raise StepError("assert_file_open_bytes: target required")
    return args


def run(ctx: Any, args: Any, *, mode: str) -> str:
    args = validate(args)
    if getattr(ctx, "dry_run", False):
        return "dry-run; no byte observation"
    manifest = json.loads((ctx.case_dir / "file-open-fixture.json").read_text(encoding="utf-8"))
    if manifest.get("schema") != "qa.file-open-fixture.v1" or manifest.get("mode") != mode:
        raise StepError("assert_file_open_bytes: missing or mismatched fixture")
    if not hasattr(ctx, "_file_open_paths"):
        ctx._file_open_paths = {}
    path = args.get("path")
    observed_temp = False
    archive_copy = (ctx.case_dir.name in {"TC-BV2-OFFLINE-TEMP-001", "TC-BV2-OFFLINE-TEMP-002"}
                    and args.get("selector") == '[data-testid="html-preview"][data-local-source="remote-temp"]')
    if args.get("selector"):
        sftp_preview = (mode == "native" and ctx.case_dir.name == "TC-BV2-OFFLINE-SFTP-001"
                        and args["selector"] == '[data-testid="html-preview"][data-local-source="remote-temp"]')
        attribute = "data-local-path" if archive_copy or sftp_preview else "data-path"
        read_paths = f"els => els.map(el => el.getAttribute('{attribute}'))"
        script = "return (" + read_paths + ")(Array.from(document.querySelectorAll(" + json.dumps(args["selector"]) + ")));"
        paths = ctx.session.execute(script) if mode == "native" else ctx.page.locator(args["selector"]).evaluate_all(read_paths)
        if not isinstance(paths, list) or len(paths) != 1 or not paths[0]:
            raise StepError("assert_file_open_bytes: expected one observed file viewer path")
        path = paths[0]
        if "same_path_as" in args and path != ctx._file_open_paths.get(args["same_path_as"]):
            raise StepError("assert_file_open_bytes: observed path does not match the retained path")
        observed_temp = True
    if not path:
        path = ctx._file_open_paths.get(args.get("remember"))
    if not isinstance(path, str) or not path:
        raise StepError("assert_file_open_bytes: no retained path")
    if mode == "native":
        if Path(path).is_symlink():
            raise StepError("assert_file_open_bytes: symlink refused")
        target = Path(path).resolve()
        fixture_root = Path(manifest["root"]).resolve()
        is_owned_temp = target.parent.name.startswith("taomni-viewer-") and target.is_relative_to(Path(tempfile.gettempdir()).resolve())
        if archive_copy and (not is_owned_temp or target.name != "static.htm"):
            raise StepError("assert_file_open_bytes: expected the observed HTML archive copy")
        report = {
            "TC-BV2-OFFLINE-SFTP-001": ("SFTP", "offline-review.htm"),
            "TC-BV2-OFFLINE-MAIL-001": ("Mail", "report.htm"),
        }.get(ctx.case_dir.name)
        if report:
            origin, name = report
            if not is_owned_temp or target.name != name:
                raise StepError(f"assert_file_open_bytes: expected the controlled {origin} report")
            if observed_temp and {item.name for item in target.parent.iterdir()} != {target.name}:
                raise StepError(f"assert_file_open_bytes: unexpected {origin} siblings")
        retained = path in ctx._file_open_paths.values()
        if not target.is_relative_to(fixture_root) and not (is_owned_temp and (observed_temp or retained)):
            raise StepError("assert_file_open_bytes: path outside fixture or observed controlled temp")
        if target.is_symlink():
            raise StepError("assert_file_open_bytes: symlink refused")
        def read() -> dict:
            try:
                data = target.read_bytes()
                return {"exists": True, "size": len(data), "sha256": hashlib.sha256(data).hexdigest()}
            except FileNotFoundError:
                if report:
                    return {"exists": False, "directoryExists": target.parent.exists()}
                return {"exists": False}
    else:
        if archive_copy and not re.fullmatch(r"/preview/\.viewer-temp/[a-f0-9-]{36}/static\.htm", path):
            raise StepError("assert_file_open_bytes: expected the observed VFS HTML archive copy")
        if not path.startswith(manifest["root"] + "/") and not (path.startswith("/preview/.viewer-temp/") and (observed_temp or path in ctx._file_open_paths.values())):
            raise StepError("assert_file_open_bytes: path outside fixture or observed VFS temp")
        def read() -> dict:
            return ctx.page.evaluate(READ_VFS, path)
    if archive_copy and not single_archive_entry(ctx, mode, path):
        raise StepError("assert_file_open_bytes: unexpected archive siblings in temporary directory")
    expected_digest = args.get("sha256")
    if "equals" in args:
        expected_digest = hashlib.sha256(str(args["equals"]).encode("utf-8")).hexdigest()
    started = time.monotonic()
    timeout = float(args.get("timeout_sec", 10))
    record: dict[str, Any] = {"mode": mode, "path": path, "passed": False, "samples": []}
    if "same_path_as" in args:
        record["samePathAs"] = args["same_path_as"]
    if archive_copy:
        record["onlyMember"] = True
    try:
        while True:
            try:
                value = read()
            except PermissionError as error:
                # Windows may deny a reader during atomic save. An access error
                # cannot prove absence, an empty file or a successful save.
                if mode != "native" or sys.platform != "win32":
                    raise
                elapsed = time.monotonic() - started
                record["samples"].append({"readError": str(error), "elapsedMs": elapsed * 1000})
                if elapsed >= timeout:
                    raise
                time.sleep(0.1)
                continue
            exists = value["exists"]
            digest = value["sha256"] if exists else hashlib.sha256(b"").hexdigest()
            matched = not exists if args.get("absent") else exists and digest == expected_digest
            if value.get("directoryExists"):
                matched = False
            record["samples"].append({"exists": exists, "size": value.get("size", 0), "sha256": digest,
                                      **({"directoryExists": value["directoryExists"]} if "directoryExists" in value else {}),
                                      "elapsedMs": (time.monotonic() - started) * 1000})
            if matched:
                if args.get("remember"):
                    ctx._file_open_paths[args["remember"]] = path
                record["passed"] = True
                return f"{mode} independent byte postcondition matched: {path}"
            if time.monotonic() - started >= timeout:
                raise StepError(f"assert_file_open_bytes: bytes/existence differ for {path}")
            time.sleep(0.1)
    finally:
        with (ctx.case_dir / "file-open-byte-observations.jsonl").open("a", encoding="utf-8") as stream:
            stream.write(json.dumps(record, ensure_ascii=False) + "\n")


def native(ctx: Any, args: Any) -> str:
    return run(ctx, args, mode="native")
