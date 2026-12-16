"""Cross-mode platform workspace root for the Workspaces-mode QA cases.

The workspace-first shell needs a real directory to mount as a workspace root.
Browser preview exposes its virtual filesystem at ``/preview``; native runs need
an isolated host directory. This fixture hands both to step templates as
``${fixture.platform_workspace_root}`` so one case can run in browser *and*
native mode without branching its steps.

Unlike ``workspace_root`` this fixture does not skip browser mode: the VFS root
already exists and is writable through the ``workspace_*`` stubs.
"""

from __future__ import annotations

import tempfile
from pathlib import Path
from typing import Any

BROWSER_ROOT = "/preview"


def browser_eval(page: Any, script: str, arg: Any = None, *, attempts: int = 5):
    """Evaluate a fixture seed script, retrying if the shell reloads mid-boot.

    Fixtures run before the first case step; a Vite HMR reconnect or a slow
    first mount can replace the execution context right after goto. Retrying
    only on that explicit error keeps seed failures loud while avoiding a
    spurious setup failure.
    """
    last: Exception | None = None
    for attempt in range(attempts):
        try:
            return page.evaluate(script, arg)
        except Exception as exc:  # noqa: BLE001
            last = exc
            if "Execution context was destroyed" not in str(exc) or attempt == attempts - 1:
                raise
            page.wait_for_timeout(600)
    raise last  # pragma: no cover

SEED_FILES = {
    "README.md": "# platform workspace root\n\nSeeded by the qa-ui-auto platform_workspace_root fixture.\n",
    "src/index.ts": "export const platform = \"workspace\";\n",
}


def setup(ctx: Any) -> None:
    cfg = getattr(ctx, "cfg", {}) or {}
    mode = (cfg.get("app") or {}).get("mode", "browser")
    values: dict[str, str] = getattr(ctx, "values")

    if mode != "native":
        page = getattr(ctx, "page", None)
        if page is None:
            raise RuntimeError("platform_workspace_root needs a browser page")
        page.goto(cfg["app"]["base_url"], wait_until="domcontentloaded")
        browser_eval(
            page,
            """async ({root, files}) => {
              const vfs = await import('/src/stubs/localVfs.ts');
              try { await vfs.vfsStat(root + '/src'); } catch { await vfs.vfsMkdir(root + '/src'); }
              for (const [name, text] of Object.entries(files)) await vfs.vfsWriteText(root + '/' + name, text);
            }""",
            {"root": BROWSER_ROOT, "files": SEED_FILES},
        )
        values["platform_workspace_root"] = BROWSER_ROOT
        return

    report_root = Path(getattr(ctx, "report_root", Path("qa-ui-auto-report"))).resolve()
    base = report_root / "platform-workspaces"
    base.mkdir(parents=True, exist_ok=True)
    case_id = str(getattr(ctx, "case_id", "case"))
    worker = int(getattr(ctx, "worker_id", 0))
    root = Path(tempfile.mkdtemp(prefix=f"{case_id}-w{worker}-", dir=str(base)))
    # WebDriver `fill` sends Shift+- for `_` as a plain `-` in some native
    # drivers, so paths typed into app dialogs would not round-trip. Keep the
    # fixture directory name to [a-z0-9-] only.
    if "_" in root.name:
        cleaned = root.with_name(root.name.replace("_", "-"))
        root.rename(cleaned)
        root = cleaned
    for name, content in SEED_FILES.items():
        dest = root / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(content.encode("utf-8"))
    values["platform_workspace_root"] = root.as_posix()


def teardown(ctx: Any) -> None:
    # Keep the tree as failure evidence; report rotation prunes it.
    _ = ctx
