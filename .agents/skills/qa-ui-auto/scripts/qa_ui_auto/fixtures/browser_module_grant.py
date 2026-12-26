"""Browser-model fixture: one synthetic grant, never a native capability."""
from __future__ import annotations
import json

KEY = "taomni.browser.preview.module-grants.v1"

def setup(ctx):
    if ctx.cfg["app"]["mode"] != "browser":
        raise RuntimeError("Module grant samples belong to the isolated preview only")
    rows = [{"grant": {"key": {"module": "taomni-plugin-mail", "capability": "mail.attachment-preview",
            "identity": "idn-default"}, "versionAtGrant": "1.0", "grantedAt": 1}, "scope": "persistent"}]
    script = """try {if (!localStorage.getItem(%s))localStorage.setItem(%s,%s)}catch{}""" % (
        json.dumps(KEY), json.dumps(KEY), json.dumps(json.dumps(rows)))
    ctx.page.context.add_init_script(script)

def teardown(ctx):
    # reset_db discards the private browser context after the case.
    pass
