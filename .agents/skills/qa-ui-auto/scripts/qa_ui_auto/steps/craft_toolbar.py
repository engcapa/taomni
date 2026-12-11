"""Exercise the title-bar Open command customization in the live Office canvas."""

from . import StepError, verb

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
            if (action === "add") await api.execute("tools.customizeRibbon", {qatAdd: "file.open"});
            return (await api.uiInspect()).ui.ribbon?.qat ?? [];
          }
          if (action === "add") await api.execute("app.qat", {add: "app.openDialog"});
          return (await api.execute("app.qat", {})).map(item => item.id);
        }""",
        {"editor": editor, "action": action}, timeout=8000,
    )
    expected = "file.open" if editor == "wordcraft" else "app.openDialog"
    if expected not in commands:
        raise StepError(f"{editor} quick access commands lack {expected}: {commands!r}")
