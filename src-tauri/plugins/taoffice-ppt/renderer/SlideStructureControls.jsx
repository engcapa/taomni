import { ChevronDown, CopyPlus, FilePlus2, Trash2 } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";

const { React, ReactDOM } = globalThis.__taomniHost;

export function SlideStructureControls({ active, slide, count, layouts, busy, limit, change, label, platform }) {
  const [anchor, setAnchor] = React.useState(null);
  const menu = React.useRef(null);
  const id = React.useId();
  const open = active && anchor?.slide === slide;
  const create = label("新建幻灯片", "New slide");
  const duplicate = label("复制幻灯片", "Duplicate slide");
  const remove = label("删除幻灯片", "Delete slide");
  const chord = platform === "macos" ? "⌘D" : "Ctrl+D";
  const availability = busy ? label("正在更新幻灯片…", "Updating slides…")
    : count >= limit ? label("演示文稿已达到幻灯片上限。", "The presentation has reached its slide limit.")
      : count < 2 ? label("至少保留一张幻灯片。", "Keep at least one slide.")
        : !layouts.length ? label("当前演示文稿没有可用的幻灯片版式。", "No registered slide layout is available.") : "";

  function close(restore) {
    if (restore && anchor?.button.isConnected) anchor.button.focus({ preventScroll: true });
    setAnchor(null);
  }

  React.useLayoutEffect(() => {
    if (open) menu.current?.querySelector("button")?.focus({ preventScroll: true });
    else if (anchor) setAnchor(null);
  }, [open, anchor]);

  React.useEffect(() => {
    if (!open) return;
    const owner = anchor.button.ownerDocument;
    function outside(event) {
      if (!anchor.button.contains(event.target) && !menu.current?.contains(event.target)) setAnchor(null);
    }
    function reset() { setAnchor(null); }
    owner.addEventListener("pointerdown", outside, true);
    owner.addEventListener("focusin", outside);
    owner.defaultView.addEventListener("resize", reset);
    return () => {
      owner.removeEventListener("pointerdown", outside, true);
      owner.removeEventListener("focusin", outside);
      owner.defaultView.removeEventListener("resize", reset);
    };
  }, [open, anchor]);

  function openPicker(event) {
    if (busy) return;
    if (open) { close(true); return; }
    const button = event.currentTarget;
    const { left, bottom } = button.getBoundingClientRect();
    const { innerWidth, innerHeight } = button.ownerDocument.defaultView;
    const width = Math.min(232, innerWidth - 16);
    const top = Math.max(8, Math.min(bottom + 6, innerHeight - 136));
    setAnchor({ button, slide, style: { left: Math.max(8, Math.min(left, innerWidth - width - 8)),
      top, width, maxHeight: innerHeight - top - 8 } });
  }

  function navigateLayouts(event) {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close(true);
      return;
    }
    const buttons = Array.from(menu.current.querySelectorAll("button"));
    const index = buttons.indexOf(event.target);
    const next = { ArrowDown: index + 2, ArrowUp: index - 2, ArrowRight: index + 1, ArrowLeft: index - 1,
      Home: 0, End: buttons.length - 1 }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    buttons[(next + buttons.length) % buttons.length]?.focus();
  }

  return <>
    <IconButton className="taoffice-ribbon-icon taoffice-ppt-layout-trigger" data-testid="taoffice-ppt-insert-slide" label={create}
      disabled={!layouts.length || count >= limit} aria-disabled={busy || undefined} aria-describedby={availability ? id + "-status" : undefined}
      aria-expanded={Boolean(open)} aria-controls={open ? id + "-layouts" : undefined} onClick={openPicker}>
      <FilePlus2 size={17} aria-hidden="true" />
      <ChevronDown size={11} aria-hidden="true" />
    </IconButton>
    <IconButton className="taoffice-ribbon-icon" data-testid="taoffice-ppt-duplicate-slide" label={duplicate} hint={duplicate + " (" + chord + ")"}
      disabled={count >= limit} aria-disabled={busy || undefined} aria-describedby={availability ? id + "-status" : undefined}
      onClick={() => !busy && change("duplicate")}>
      <CopyPlus size={17} aria-hidden="true" />
    </IconButton>
    <IconButton className="taoffice-ribbon-icon" data-testid="taoffice-ppt-delete-slide" label={remove} hint={remove + " (Delete)"}
      disabled={count < 2} aria-disabled={busy || undefined} aria-describedby={availability ? id + "-status" : undefined}
      onClick={() => !busy && change("delete")}>
      <Trash2 size={17} aria-hidden="true" />
    </IconButton>
    {availability && <span className="taoffice-ppt-structure-status" role="status" id={id + "-status"}>{availability}</span>}
    {open && ReactDOM.createPortal(
      <div ref={menu} id={id + "-layouts"} className="taoffice-ppt-layout-picker" style={anchor.style}
        role="group" aria-label={label("幻灯片版式", "Slide layouts")} data-testid="taoffice-ppt-slide-layouts" onKeyDown={navigateLayouts}>
        {layouts.map(({ id, name, type }, index) => <Button key={id} data-testid="taoffice-ppt-slide-layout" data-layout-type={type ?? ""}
          onClick={() => {
            close(true);
            change("insert", id);
          }}>
          <span className="taoffice-ppt-layout-miniature" aria-hidden="true"><i /><i /><i /></span>
          {name || (type === "blank" ? label("空白", "Blank") : label("版式", "Layout") + " " + (index + 1))}
        </Button>)}
      </div>, anchor.button.ownerDocument.body)}
  </>;
}
