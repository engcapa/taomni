import { numericCell } from "./workbookEdits.js";

const { React } = globalThis.__taomniHost;
const { useEffect, useId, useRef, useState } = React;

export function CellEdit({ type, address, value, onChange, label, platform, onCommit, onCancel, onSave }) {
  const errorId = useId();
  const input = useRef(null);
  const finished = useRef(false);
  const committing = useRef(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    input.current?.focus();
    const field = input.current;
    field?.setSelectionRange(field.value.length, field.value.length);
  }, []);

  async function commit(move = null, focusCell = true) {
    if (finished.current || committing.current) return false;
    const next = type === "number" ? value.trim() : value;
    if (type === "number" && (!numericCell.test(next) || !Number.isFinite(Number(next)))) {
      setError(label("请输入有效数字。", "Enter a valid number."));
      return false;
    }
    try {
      const result = onCommit(next, move, focusCell);
      if (result instanceof Promise) {
        committing.current = true;
        setBusy(true);
      }
      if (!(await result)) {
        setError(label("此编辑超出工作簿限制。", "This edit exceeds the workbook's limits."));
        return false;
      }
      finished.current = true;
      return true;
    } catch (failure) {
      setError(failure?.message ?? String(failure));
      return false;
    } finally {
      if (committing.current) {
        committing.current = false;
        setBusy(false);
      }
    }
  }

  return <div className="taoffice-excel-edit" data-testid="taoffice-excel-cell-editor">
    <input ref={input} className="taomni-input" data-testid="taoffice-excel-input"
      aria-label={label(`编辑单元格 ${address}`, `Edit cell ${address}`)} aria-invalid={!!error}
      aria-describedby={error ? errorId : undefined}
      maxLength={type === "input" ? 32767 : 960} value={value} readOnly={busy} aria-busy={busy} onChange={(event) => { onChange(event.target.value); setError(""); }}
      onBlur={() => commit(null, false)}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || event.keyCode === 229) return;
        const mod = platform === "macos" ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
        if (mod && !event.altKey && !event.shiftKey && event.key === "s") {
          event.preventDefault();
          event.stopPropagation();
          void commit().then((saved) => { if (saved) onSave(); });
          return;
        }
        if (event.ctrlKey || event.metaKey || event.altKey || !["Escape", "Enter", "Tab"].includes(event.key)) return;
        event.preventDefault();
        event.stopPropagation();
        if (committing.current) return;
        if (event.key === "Escape") {
          finished.current = true;
          onCancel();
        } else {
          commit(event);
        }
      }} />
    {error && <span id={errorId} role="alert" data-testid="taoffice-excel-input-error">{error}</span>}
  </div>;
}
