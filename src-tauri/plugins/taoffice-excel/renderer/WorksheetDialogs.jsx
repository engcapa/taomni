import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal.tsx";

const { React } = globalThis.__taomniHost;

export function WorksheetDimensionDialog({ request, label, onApply, onClose }) {
  const isRow = request.kind === "row";
  const min = isRow ? 6 : 3;
  const max = isRow ? 409 : 60;
  const [value, setValue] = React.useState(() => String(request.initial));
  const [error, setError] = React.useState("");
  const [pending, setPending] = React.useState(false);

  async function submit(event) {
    event?.preventDefault();
    const numeric = Number(value);
    if (!Number.isFinite(numeric) || numeric < min || numeric > max) {
      setError(isRow
        ? label(`请输入 ${min} 到 ${max} 之间的行高。`, `Enter a row height between ${min} and ${max}.`)
        : label(`请输入 ${min} 到 ${max} 之间的列宽。`, `Enter a column width between ${min} and ${max}.`));
      return;
    }
    setPending(true);
    setError("");
    try {
      const applied = await onApply(numeric);
      if (applied) onClose(true);
      else setError(label("无法应用尺寸更改。", "Could not apply the size change."));
    } catch (failure) {
      setError(failure?.message ?? String(failure));
    } finally {
      setPending(false);
    }
  }

  return <Modal title={isRow ? label("设置行高", "Row height") : label("设置列宽", "Column width")}
    testId="taoffice-excel-dimension-dialog" initialFocus='[data-testid="taoffice-excel-dimension-input"]'
    returnFocus={request.opener} onCancel={() => onClose(false)}
    footer={<>
      <Button data-testid="taoffice-excel-dimension-cancel" onClick={() => onClose(false)}>{label("取消", "Cancel")}</Button>
      <Button variant="primary" data-testid="taoffice-excel-dimension-apply" disabled={pending || !value.trim()}
        onClick={submit}>{label("确定", "Apply")}</Button>
    </>}>
    <form onSubmit={submit}>
      <label className="taoffice-excel-dialog-field">
        <span>{isRow ? label("行高 (磅)", "Row height (pt)") : label("列宽 (字符)", "Column width (chars)")}</span>
        <input className="taomni-input" type="number" min={min} max={max} step={0.5}
          data-testid="taoffice-excel-dimension-input" value={value}
          onChange={(event) => { setValue(event.target.value); setError(""); }} />
      </label>
      {error && <p role="alert" className="taoffice-excel-feedback">{error}</p>}
    </form>
  </Modal>;
}

export function WorksheetRenameDialog({ request, label, onApply, onClose }) {
  const [name, setName] = React.useState(request.currentName);
  const [error, setError] = React.useState("");
  const [pending, setPending] = React.useState(false);

  async function submit(event) {
    event?.preventDefault();
    const trimmed = name.trim();
    if (!trimmed) {
      setError(label("请输入工作表名称。", "Enter a worksheet name."));
      return;
    }
    if (trimmed === request.currentName) {
      onClose(false);
      return;
    }
    setPending(true);
    setError("");
    try {
      const applied = await onApply(trimmed);
      if (applied) onClose(true);
    } catch (failure) {
      setError(failure?.message ?? String(failure));
    } finally {
      setPending(false);
    }
  }

  return <Modal title={label("重命名工作表", "Rename worksheet")}
    testId="taoffice-excel-sheet-rename-dialog" initialFocus='[data-testid="taoffice-excel-sheet-rename-input"]'
    returnFocus={request.opener} onCancel={() => onClose(false)}
    footer={<>
      <Button data-testid="taoffice-excel-sheet-rename-cancel" onClick={() => onClose(false)}>{label("取消", "Cancel")}</Button>
      <Button variant="primary" data-testid="taoffice-excel-sheet-rename-apply" disabled={pending || !name.trim()}
        onClick={submit}>{label("确定", "Rename")}</Button>
    </>}>
    <form onSubmit={submit}>
      <label className="taoffice-excel-dialog-field">
        <span>{label("工作表名称", "Worksheet name")}</span>
        <DocumentTextInput className="taomni-input" data-testid="taoffice-excel-sheet-rename-input"
          value={name} maxLength={31} onEdit={(next) => { setName(next); setError(""); }} />
      </label>
      {error && <p role="alert" className="taoffice-excel-feedback">{error}</p>}
    </form>
  </Modal>;
}
