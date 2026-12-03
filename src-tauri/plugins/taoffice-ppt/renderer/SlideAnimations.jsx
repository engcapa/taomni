import { Play, Sparkles, X } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";
import { slideEditText } from "./slideTextFormat.js";
import { changeAnimation, readSlideAnimations, slideAnimationEffects, slideAnimationKey } from "./presentationAnimations.js";

const { React } = globalThis.__taomniHost;

function effectName(effect, label) {
  switch (effect) {
    case "appear": return label("出现", "Appear");
    case "fade": return label("淡入", "Fade");
    case "fly": return label("飞入", "Fly in");
    case "zoom": return label("缩放", "Zoom");
    default: return label("无", "None");
  }
}

export function useSlideAnimationEditor({ slide, draft, boxes, selection, available, editable, active, label }) {
  const id = React.useId();
  const trigger = React.useRef(null);
  const opener = React.useRef(null);
  const targetInput = React.useRef(null);
  const closeButton = React.useRef(null);
  const [open, setOpen] = React.useState(false);
  const [choice, setChoice] = React.useState(null);
  const key = slideAnimationKey(slide.path);
  const original = React.useMemo(() => readSlideAnimations(slide.xml), [slide.xml]);
  const entries = draft.edits.get(key) ?? original.entries;
  const names = new Map(boxes.map(({ id, name, paragraphs }) => {
    const visible = paragraphs.map((paragraph) => slideEditText(paragraph, draft.edits.get(paragraph.id))).join(" ").trim();
    return [id, visible || name || label("形状", "Shape") + " " + id];
  }));
  const override = choice?.path === slide.path && choice.after === selection;
  const requested = override ? choice.id : selection?.path === slide.path ? selection.id : null;
  const target = names.has(requested) ? requested : names.keys().next().value;
  const effect = entries.find((entry) => entry.shape === target)?.effect ?? "none";
  const canEdit = available && editable && original.editable && Boolean(target);
  const reason = !original.editable
    ? label("此页含高级动画。请在 PowerPoint 中编辑和放映。", "This slide contains advanced animations. Edit and play them in PowerPoint.")
    : !target ? label("此页没有可设置动画的对象。", "This slide has no objects available for animation.")
      : !canEdit ? label("当前演示文稿不可编辑。", "The presentation cannot be edited right now.") : "";

  React.useLayoutEffect(() => {
    if (open && available && active) (targetInput.current?.disabled ? closeButton.current : targetInput.current)?.focus();
  }, [open]);

  function close() {
    setOpen(false);
    const targetControl = opener.current?.getClientRects?.().length ? opener.current : trigger.current;
    opener.current = null;
    if (active && targetControl?.getClientRects?.().length) targetControl.focus({ preventScroll: true });
  }

  function openFor(shapeId, origin) {
    if (!available) return;
    opener.current = origin ?? null;
    if (shapeId && names.has(shapeId)) setChoice({ path: slide.path, id: shapeId, after: selection });
    setOpen(true);
  }

  function update(next) {
    if (!canEdit) return;
    const baseline = JSON.stringify(next) === JSON.stringify(original.entries) ? original.entries : next;
    draft.edit(key, baseline, original.entries);
  }

  return {
    openFor,
    controls: (preview) => <div className="taoffice-ppt-transition-controls">
      <Button ref={trigger} data-testid="taoffice-ppt-animation-open" aria-expanded={open && available}
        aria-controls={id} disabled={!available} onClick={() => { opener.current = null; if (open) close(); else setOpen(true); }}>
        <Sparkles size={14} aria-hidden="true" />{label("动画窗格", "Animation Pane")}
      </Button>
      <Button data-testid="taoffice-ppt-animation-preview" disabled={!available || effect === "none"}
        onClick={(event) => preview(entries.find((entry) => entry.shape === target), event.currentTarget)}>
        <Play size={14} aria-hidden="true" />{label("预览动画", "Preview animation")}
      </Button>
    </div>,
    panel: open && available ? <aside className="taoffice-ppt-animation-pane taomni-scroll-y" id={id}
      data-testid="taoffice-ppt-animation-pane" aria-labelledby={id + "-title"}
      onKeyDown={(event) => {
        if (event.key !== "Escape" || event.nativeEvent.isComposing || event.keyCode === 229
          || event.target === targetInput.current) return;
        event.preventDefault();
        event.stopPropagation();
        close();
      }}>
      <header>
        <h2 id={id + "-title"}>{label("动画窗格", "Animation Pane")}</h2>
        <IconButton ref={closeButton} label={label("关闭动画窗格", "Close animation pane")}
          data-testid="taoffice-ppt-animation-close" onClick={close}><X size={15} aria-hidden="true" /></IconButton>
      </header>
      {reason && <p role="status" id={id + "-hint"}>{reason}</p>}
      {entries.length ? <ol className="taoffice-ppt-animation-list" aria-label={label("播放顺序", "Playback order")}>
        {entries.map((entry) => <li key={entry.shape} data-testid="taoffice-ppt-animation-item"
          data-shape={entry.shape} data-effect={entry.effect}>
          <span>{names.get(entry.shape) ?? label("形状", "Shape") + " " + entry.shape} · {effectName(entry.effect, label)}</span>
        </li>)}
      </ol> : original.editable && <p>{label("当前幻灯片没有动画", "No animations on this slide")}</p>}
      {entries.length > 0 && <Button data-testid="taoffice-ppt-animation-clear" disabled={!canEdit}
        onClick={() => { update([]); targetInput.current?.focus(); }}>{label("全部清除", "Clear all")}</Button>}
      <label className="taoffice-ppt-animation-target">
        <span>{label("作用对象", "Target object")}</span>
        <select ref={targetInput} className="taomni-input" data-testid="taoffice-ppt-animation-target" value={target ?? ""}
          disabled={!canEdit} aria-describedby={reason ? id + "-hint" : undefined}
          onChange={(event) => setChoice({ path: slide.path, id: event.currentTarget.value, after: selection })}>
          {[...names].map(([key, name]) => <option key={key} value={key}>{name}</option>)}
        </select>
      </label>
      <fieldset disabled={!canEdit} aria-describedby={reason ? id + "-hint" : undefined}>
        <legend>{label("效果", "Effect")}</legend>
        {["none", ...slideAnimationEffects].map((value) => <label key={value}>
          <input className="taomni-radio" type="radio" name={id + "-effect"} value={value} checked={effect === value}
            data-testid={"taoffice-ppt-animation-" + value} onChange={() => update(changeAnimation(entries, target, value))} />
          {effectName(value, label)}
        </label>)}
      </fieldset>
    </aside> : null,
  };
}
