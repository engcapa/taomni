"""Browser-only module model; no native package, registry or signature is seeded."""
import json


def _seed(ctx, key):
    if (ctx.cfg.get("app") or {}).get("mode", "browser") != "browser":
        raise RuntimeError("module_preview is browser-only; native must install an official signed archive")
    # reset_db's one-per-context script must run before seeding. A subsequent
    # case navigation/reload preserves this explicit preview-only model.
    ctx.page.goto(ctx.cfg["app"]["base_url"])
    ctx.page.evaluate("([key, value]) => localStorage.setItem(key, value)",
                      [key, json.dumps({"lifecycle": "installed", "values": []})])


def setup(ctx):
    _seed(ctx, "taomni.preview.modules.v1")


def setup_vnc(ctx):
    _seed(ctx, "taomni.preview.modules.vnc.v1")


def setup_rdp(ctx):
    _seed(ctx, "taomni.preview.modules.rdp.v1")


def setup_mail(ctx):
    _seed(ctx, "taomni.preview.modules.mail.v1")


def setup_sockscap(ctx):
    _seed(ctx, "taomni.preview.modules.sockscap.v1")


def setup_browser_drafts(ctx):
    """Use the installed model in Browser and real signed files on the desktop."""
    if (ctx.cfg.get("app") or {}).get("mode", "browser") == "browser":
        _seed(ctx, "taomni.preview.modules.tao-browser.v1")
        # Exercise the admitted workbench in the browser-only stub. No
        # activation, permissions or submitted addresses are pre-populated.
        ctx.page.evaluate("([key, value]) => localStorage.setItem(key, value)",
                          ["taomni.preview.tao-browser.compat.v1", json.dumps({"enabled": True})])
        return
    import os
    from pathlib import Path
    from .browser_compat.package import Package, check
    check(ctx.cfg["app"]["mode"] == "native" and ctx.case_id == "TC-BV2-DRAFT-002"
          and tuple(ctx.fixtures) == ("reset_db", "browser_draft_installation")
          and os.getenv("TAOMNI_QA_BROWSER_COMPAT") == "1"
          and not os.getenv("TAOMNI_QA_BROWSER_PUBLIC")
          and not os.getenv("TAOMNI_QA_BROWSER_DIAGNOSTIC"),
          "Draft moves require a controlled native comparison installation")
    package = Package(ctx, release=False)
    receipt = Path(ctx.case_dir) / "browser-draft-installation.json"
    with receipt.open("x", encoding="utf-8") as out:
        json.dump(package.descriptor, out, sort_keys=True)
