"""Exercise the title-bar Open command customization in the live Office canvas."""

from . import StepError, verb
from .assertions import assert_readonly_result

_FRAME = '[data-testid="file-viewer"][data-active="true"] [data-testid="taoffice-craft"] iframe'


@verb("craft_toolbar_open_command")
def craft_toolbar_open_command(ctx, args):
    if not isinstance(args, dict) or set(args) != {"editor", "action"}:
        raise StepError("craft_toolbar_open_command expects editor and action")
    editor, action = args["editor"], args["action"]
    if editor not in {"wordcraft", "deckcraft"} or action not in {"add", "assert"}:
        raise StepError("Expected WordCraft or DeckCraft and add or assert")
    if ctx.dry_run:
        return

    canvas = ctx.page.frame_locator(_FRAME).locator("canvas").first
    commands = canvas.evaluate(
        """async (_, {editor, action}) => {
          const api = window[editor];
          if (editor === "wordcraft") {
            if (action === "add") {
              await api.execute("tools.customizeRibbon", {qatRemove: "file.open"});
              await api.execute("tools.customizeRibbon", {qatAdd: "file.open"});
            }
            return (await api.uiInspect()).ui.ribbon?.qat ?? [];
          }
          if (action === "add") {
            await api.execute("app.qat", {remove: "app.openDialog"});
            await api.execute("app.qat", {add: "app.openDialog"});
          }
          return (await api.execute("app.qat", {})).map(item => item.id);
        }""",
        {"editor": editor, "action": action}, timeout=8000,
    )
    expected = "file.open" if editor == "wordcraft" else "app.openDialog"
    if expected not in commands:
        raise StepError(f"{editor} quick access commands lack {expected}: {commands!r}")


# Logical points inside each editor's own canvas at the English default size.
# Tab clicks are deliberately independent of the title menu and command API.
_RIBBON = {
    "wordcraft": (130, 183, 242, 270),
    "gridcraft": (154, 212, 299, 331),
    "deckcraft": (134, 190, 222, 250),
}


@verb("assert_craft_ribbon")
def assert_craft_ribbon(ctx, editor):
    if editor not in _RIBBON:
        raise StepError("Expected an Office editor with a ribbon")
    if ctx.dry_run:
        return
    canvas = ctx.page.frame_locator(_FRAME).locator("canvas").first
    inspect = """async (el, editor) => {
        const state = await window[editor].uiInspect();
        const box = el.getBoundingClientRect();
        const ui = state.ui;
        return {tab: ui.tab ?? ui.ribbonTab ?? ui.ribbon_tab,
            file: Boolean(state.backstage || ui.backstage),
            sx: box.width / state.window[0], sy: box.height / state.window[1]};
    }"""
    metrics = canvas.evaluate(inspect, editor, timeout=10000)

    def click(x, y):
        canvas.click(position={"x": x * metrics["sx"], "y": y * metrics["sy"]})

    def expect(**expected):
        def check():
            observed = canvas.evaluate(inspect, editor, timeout=8000)
            if any(observed.get(k) != v for k, v in expected.items()):
                raise StepError(f"{editor} expected {expected}, observed {observed}")
            return True
        assert_readonly_result({"timeout_sec": 8}, check)

    insert, draw, new, open_file = _RIBBON[editor]
    click(insert, 53)
    expect(tab="Insert", file=False)
    click(draw, 53)
    expect(tab="Draw", file=False)
    click(20, 18)
    click(32, 45)
    expect(file=True)
    ctx.page.keyboard.press("Escape")
    expect(file=False, tab="Draw")

    # Observe the actual requests, without replacing the editor's handlers.
    canvas.evaluate("""() => {
        window.__qaFileRequests = [];
        for (const name of ["choose-document", "new-document"]) {
            window.addEventListener("taoffice:" + name, () => window.__qaFileRequests.push(name), {once:true});
        }
    }""")
    for x, expected in [(open_file, ["choose-document"]), (new, ["choose-document", "new-document"])]:
        click(x, 18)

        def requested():
            observed = canvas.evaluate("() => window.__qaFileRequests", timeout=8000)
            if observed != expected:
                raise StepError(f"{editor} expected {expected}, observed {observed}")
            return True

        assert_readonly_result({"timeout_sec": 8}, requested)
        ctx.page.get_by_test_id("text-input-dialog-cancel").click(timeout=8000)
