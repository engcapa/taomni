import { createPortal } from "react-dom";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { columnName } from "./workbook.js";
import { useWorkbookPopover } from "./useWorkbookPopover.js";

const { React } = globalThis.__taomniHost;

export function WorkbookSortPopover({ request, label, onLoad, onApply, onClose }) {
  const { panel, owner, close } = useWorkbookPopover(request, onClose);
  const columnSelect = React.useRef(null);
  const pending = React.useRef(false);
  const mounted = React.useRef(false);
  const [columns, setColumns] = React.useState(null);
  const [column, setColumn] = React.useState(0);
  const [direction, setDirection] = React.useState("ascending");
  const [busy, setBusy] = React.useState(false);
  const [error, setError] = React.useState("");

  React.useEffect(() => {
    mounted.current = true;
    void onLoad(request.command).then(({ columns, defaultColumn }) => {
      if (!mounted.current) return;
      setColumns(columns);
      setColumn(defaultColumn);
    }).catch((failure) => { if (mounted.current) setError(failure.message); });
    return () => { mounted.current = false; };
  }, [request]);

  React.useLayoutEffect(() => {
    if (columns && owner.activeElement === panel.current) columnSelect.current?.focus();
  }, [columns, owner, panel]);

  async function perform(event) {
    event.preventDefault();
    if (!columns || pending.current) return;
    pending.current = true;
    setBusy(true);
    const applied = await onApply(request.command, column, direction);
    if (!mounted.current) return;
    pending.current = false;
    if (applied) close.current(panel.current.contains(owner.activeElement) || owner.activeElement === owner.body);
    else {
      setBusy(false);
      setError(label("无法排序。请查看工作表的提示，或重新选择排序区域。",
        "Could not sort this range. Check the worksheet feedback or select another range."));
    }
  }

  return createPortal(<form className="taoffice-excel-filter-popover taoffice-excel-sort-popover"
    aria-label={label("排序工作表", "Sort worksheet")} role="dialog" tabIndex={-1} ref={panel}
    id={request.panelId} data-testid="taoffice-excel-sort-popover" aria-busy={busy || (!columns && !error)}
    onSubmit={perform}
    onBlur={(event) => {
      if (!pending.current && event.relatedTarget && !panel.current?.contains(event.relatedTarget)
        && event.relatedTarget !== request.opener) close.current(false);
    }}
    onKeyDown={(event) => {
      if (event.key !== "Escape" || event.nativeEvent.isComposing || event.keyCode === 229) return;
      event.preventDefault();
      event.stopPropagation();
      if (!pending.current) close.current(true);
    }}>
    {columns && <>
      <label>{label("排序列", "Sort column")}
        <select className="taomni-input" ref={columnSelect} data-testid="taoffice-excel-sort-column"
          value={column} disabled={busy} onChange={(event) => setColumn(Number(event.target.value))}>
          {columns.map(({ index, name }) => <option key={index} value={index}>
            {columnName(index) + " · " + name}
          </option>)}
        </select>
      </label>
      <div className="taoffice-excel-sort-direction" role="group" aria-label={label("排序方向", "Sort direction")}>
        <Button data-testid="taoffice-excel-sort-ascending" disabled={busy} aria-pressed={direction === "ascending"}
          onClick={() => setDirection("ascending")}>{label("升序", "Ascending")}</Button>
        <Button data-testid="taoffice-excel-sort-descending" disabled={busy} aria-pressed={direction === "descending"}
          onClick={() => setDirection("descending")}>{label("降序", "Descending")}</Button>
      </div>
    </>}
    {busy && <p role="status">{label("正在排序…", "Sorting…")}</p>}
    {!columns && !error && <p role="status">{label("正在读取表头…", "Reading column headings…")}</p>}
    {error && <p role="alert">{error}</p>}
    <div className="taoffice-excel-filter-actions">
      <Button disabled={busy} data-testid="taoffice-excel-sort-cancel"
        onClick={() => close.current(true)}>{label("取消", "Cancel")}</Button>
      <Button variant="primary" type="submit" disabled={!columns} busy={busy}
        data-testid="taoffice-excel-sort-apply">{label("应用", "Apply")}</Button>
    </div>
  </form>, owner.body);
}
