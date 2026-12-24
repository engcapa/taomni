"""Read only a fixed label from the committed, run-owned TC010 test page's shell tab.
No script is injected into a site. The marker never authenticates and this
diagnostic neither asserts cookie persistence nor changes its independent oracle.
"""
import json
import re


def observe(ctx, fixture):
    server = getattr(fixture, "browser_site_servers", None)
    key = getattr(server, "regular_store_trial", None)
    origin = getattr(server, "origin", None)
    if (not isinstance(key, str) or not re.fullmatch(r"taomni\.qa\.store\.[0-9a-f]{32}", key)
            or not isinstance(origin, str) or not re.fullmatch(r"http://127\.0\.0\.[12]:[0-9]{1,5}", origin)
            or not 1 <= int(origin.rsplit(":", 1)[1]) <= 65535):
        return "unobserved"
    expected = json.dumps(origin + "/cookie/check")
    script = (
        "const rows=document.querySelectorAll('[data-testid=browser-tab][data-active=true][data-kind=web][data-phase=ready]');"
        f"if(rows.length!==1||rows[0].getAttribute('title')!=={expected}) return 'unobserved';"
        "const fields=rows[0].querySelectorAll('[data-testid=browser-tab-title]');"
        "if(fields.length!==1) return 'unobserved';"
        "const label=fields[0].textContent;"
        "for(const base of ['Cookie Identity Present','Login Required'])"
        "for(const result of ['present','absent','unavailable'])"
        "if(label===base+' [QA fixture storage: '+result+']') return result;"
        "return 'unobserved';"
    )
    try:
        value = ctx.session.execute(script)
    except Exception:
        return "unobserved"
    return value if isinstance(value, str) and value in ("present", "absent", "unavailable") else "unobserved"


def compare(previous, current):
    if previous != "present":
        return "unqualified"
    return {"present":"retained","absent":"not-retained"}.get(current, "unqualified")
