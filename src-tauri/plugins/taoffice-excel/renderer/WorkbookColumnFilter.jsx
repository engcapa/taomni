import { createPortal } from "react-dom";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { columnName } from "./workbook.js";

const { React } = globalThis.__taomniHost;

export function WorkbookColumnFilter({ request, label, onLoad, onApply, onClose }) {
  const panel = React.useRef(null);
  const owner = request.opener.ownerDocument;
  const view = owner.defaultView;
  const [values, setValues] = React.useState(null);
  const [checked, setChecked] = React.useState(new Set());
  const [error, setError] = React.useState("");
  const [busy, setBusy] = React.useState(false);
  const command = React.useRef(onClose);
  const operation = React.useRef(false);
  const active = React.useRef(false);

  React.useLayoutEffect(() => { command.current = onClose; }, [onClose]);
  React.useLayoutEffect(() => {
    const element = panel.current;
    const opener = request.opener;
    const place = () => {
      const anchor = opener.getBoundingClientRect();
      const gap = 4;
      const edge = 8;
      element.style.minWidth = Math.min(anchor.width, view.innerWidth - 2 * edge) + "px";
      const { width, height } = element.getBoundingClientRect();
      const below = anchor.bottom + gap;
      const above = anchor.top - gap - height;
      element.style.left = Math.max(edge, Math.min(anchor.left, view.innerWidth - edge - width)) + "px";
      element.style.top = (below + height <= view.innerHeight - edge
        ? below : Math.max(edge, Math.min(above, view.innerHeight - edge - height))) + "px";
    };
    const pointer = (event) => {
      if (!element.contains(event.target) && !opener.contains(event.target)) command.current(false);
    };
    const observer = new ResizeObserver(place);
    observer.observe(element);
    observer.observe(opener);
    view.addEventListener("resize", place);
    owner.addEventListener("scroll", place, true);
    owner.addEventListener("pointerdown", pointer, true);
    element.focus({ preventScroll: true });
    place();
    return () => {
      observer.disconnect();
      view.removeEventListener("resize", place);
      owner.removeEventListener("scroll", place, true);
      owner.removeEventListener("pointerdown", pointer, true);
    };
  }, [owner, request, view]);

  React.useEffect(() => {
    active.current = true;
    void onLoad(request).then(({ values, current }) => {
      if (active.current) {
        setValues(values);
        setChecked(new Set(current ?? values));
      }
    }).catch((failure) => {
      if (active.current) setError(failure.message);
    });
    return () => { active.current = false; };
  }, [request]); // One read for the workbook revision captured when opening.

  React.useLayoutEffect(() => {
    if (values && owner.activeElement === panel.current) panel.current.querySelector("input")?.focus();
  }, [owner, values]);

  async function apply(selection) {
    if (operation.current) return;
    operation.current = true;
    setBusy(true);
    setError("");
    const applied = await onApply(request, selection);
    if (!active.current) return;
    operation.current = false;
    if (applied) command.current(panel.current.contains(owner.activeElement) || owner.activeElement === owner.body);
    else {
      setBusy(false);
      setError(label("无法应用筛选，请重试。", "Could not apply the filter. Try again."));
    }
  }

  const title = label("筛选列", "Filter column") + " " + columnName(request.column);
  return createPortal(<div className="taoffice-excel-filter-popover" role="dialog" tabIndex={-1}
    id={request.panelId} aria-label={title} ref={panel} data-testid="taoffice-excel-filter-popover"
    aria-busy={busy || (!values && !error)} onKeyDown={(event) => {
      if (event.key !== "Escape" || event.nativeEvent.isComposing || event.keyCode === 229) return;
      event.preventDefault();
      event.stopPropagation();
      onClose(true);
    }} onBlur={(event) => {
      if (!operation.current && event.relatedTarget && !panel.current?.contains(event.relatedTarget)
        && event.relatedTarget !== request.opener) onClose(false);
    }}>
    {!values && !error && <p role="status">{label("正在读取筛选值…", "Reading filter values…")}</p>}
    {error && <p role="alert">{error}</p>}
    {values && <>
      <div className="taoffice-excel-filter-values" role="group" aria-label={label("筛选值", "Filter values")}>
        {values.map((value) => <label key={JSON.stringify(value)}>
          <input type="checkbox" className="taomni-checkbox" value={value ?? ""} disabled={busy} checked={checked.has(value)}
            data-testid="taoffice-excel-filter-value" onChange={(event) => {
              const next = new Set(checked);
              if (event.target.checked) next.add(value);
              else next.delete(value);
              setChecked(next);
            }} />{value === null ? label("（空白）", "(Blanks)") : value}
        </label>)}
      </div>
      <div className="taoffice-excel-filter-actions">
        <Button data-testid="taoffice-excel-filter-clear" disabled={busy} onClick={() => void apply(null)}>
          {label("清除", "Clear")}
        </Button>
        <Button variant="primary" data-testid="taoffice-excel-filter-apply" busy={busy}
          disabled={!checked.size} onClick={() => void apply([...checked])}>{label("确定", "OK")}</Button>
      </div>
    </>}
  </div>, owner.body);
}
