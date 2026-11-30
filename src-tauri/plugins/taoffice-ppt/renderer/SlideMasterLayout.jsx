import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";

const { React } = globalThis.__taomniHost;

export function SlideMasterLayout({ layouts, current, choice, enabled, active, onChoose, onApply, onClose, label, children }) {
  const first = React.useRef(null);
  const status = React.useId();
  React.useLayoutEffect(() => {
    if (active) first.current?.focus({ preventScroll: true });
  }, []);
  const candidate = layouts.find(({ id }) => id === choice);
  const unavailable = !layouts.some(({ id, compatible }) => compatible && id !== current);
  return <section className="taoffice-ppt-master" aria-label={label("幻灯片母版", "Slide Master")}
    data-testid="taoffice-ppt-master-view" onKeyDown={(event) => {
      if (event.key !== "Escape" || event.nativeEvent.isComposing || event.keyCode === 229) return;
      event.preventDefault();
      event.stopPropagation();
      onClose();
    }}>
    <div className="taoffice-ppt-master-controls">
      <label>
        {label("母版版式", "Master layout")}
        <select ref={first} data-testid="taoffice-ppt-master-layout" data-layout={choice} className="taomni-input" value={choice}
          aria-describedby={unavailable ? status : undefined} onChange={(event) => onChoose(event.currentTarget.value)}>
          {!layouts.some(({ id }) => id === current) && <option value={current}>{label("当前版式", "Current layout")}</option>}
          {layouts.map(({ id, name, compatible }, index) => <option key={id} value={id} disabled={!compatible}>
            {name || label("版式", "Layout") + " " + (index + 1)}
          </option>)}
        </select>
      </label>
      <Button data-testid="taoffice-ppt-master-apply" disabled={!enabled || !candidate?.compatible || choice === current}
        aria-describedby={unavailable ? status : undefined} onClick={() => onApply(choice)}>
        {label("应用到当前幻灯片", "Apply to current slide")}
      </Button>
      <Button data-testid="taoffice-ppt-master-exit" onClick={onClose}>{label("返回普通视图", "Return to Normal view")}</Button>
    </div>
    {unavailable && <p id={status} role="status">{label("没有其它兼容当前幻灯片占位符的版式。",
      "There are no other layouts compatible with the current slide placeholders.")}</p>}
    <div className="taoffice-ppt-slide taoffice-ppt-master-preview" data-testid="taoffice-ppt-master-preview"
      aria-label={label("所选母版版式预览", "Selected master layout preview")}>{children}</div>
  </section>;
}
