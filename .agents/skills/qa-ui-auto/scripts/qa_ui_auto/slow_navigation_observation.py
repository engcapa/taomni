"""Separate preview state from the independent original native HTTP transaction."""
import json
from pathlib import Path
from .steps import StepError


def check(ctx, phase, *, mode):
    fc = ctx if mode == "browser" else ctx.fixture_context
    if fc.case_id != "TC-BROWSER-002" or phase not in ("pending", "stopped"):
        raise StepError("Held navigation belongs only to the registered Stop case")
    if getattr(ctx, "dry_run", False):
        return "dry-run: held navigation not observed"
    if mode == "native":
        server = getattr(fc, "browser_site_servers", None)
        hold = getattr(server, "slow_document", None)
        if hold is None:
            raise StepError("Missing original held native origin")
        ok = hold.observe_pending(10) if phase == "pending" else hold.finish_at_stop()
        kind = "original-held-http-response"
    elif mode == "browser":
        # Read the public toolbar/tab and the current case's projection, never
        # a native network claim or a command that can change navigation.
        page = ctx.page
        target = '[data-testid="browser-tab"][data-active="true"]'
        actual = page.locator(target).get_attribute("data-phase")
        expected = "loading" if phase == "pending" else "stopped"
        command = "stop" if phase == "pending" else "reload"
        active_fixture = page.evaluate("""() => {
          const s = JSON.parse(localStorage.getItem('taomni.browser.qa.v1') || '{}');
          return s.holdSlowDocumentUntilStop === true;
        }""")
        ok = active_fixture is True and actual == expected and page.locator(f'[data-testid="browser-{command}"]').is_visible()
        kind = "browser-application-projection"
    else:
        raise StepError("Unsupported navigation observation mode")
    fact = {"schema":"qa.browser.held-navigation.v1", "source":kind, "phase":phase, "passed":bool(ok)}
    with (Path(ctx.case_dir)/"browser-held-navigation.jsonl").open("a",encoding="ascii") as out:
        out.write(json.dumps(fact)+"\n")
    if not ok:
        raise StepError("No single original pending navigation at this observed toolbar stage")
    return f"verified {phase}: {kind}; no TCP abort inference"
