import { Check, LockKeyhole, X } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import { numericCell } from "./workbookEdits.js";

const { React } = globalThis.__taomniHost;
const { useLayoutEffect, useId, useRef, useState } = React;

export function CellEdit({ type, address, value, label, platform, onChange, onCommit, onCancel, onSave,
  formula = false, editing = true, editable = true, onStart, formulaPoint, onCycleReference }) {
  const errorId = useId();
  const editor = useRef(null);
  const input = useRef(null);
  const field = formulaPoint?.field ?? input;
  const finished = useRef(false);
  const committing = useRef(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useLayoutEffect(() => {
    if (!editing) {
      finished.current = false;
      setError("");
    } else if (!formula) {
      const node = field.current;
      node?.focus();
      node?.setSelectionRange(node.value.length, node.value.length);
    }
  }, [editing, formula, field]);

  function commit(move = null, focusCell = true, relatedTarget = null) {
    if (committing.current) return committing.current;
    if (finished.current || !editing || !editable) return Promise.resolve(false);
    const next = type === "number" ? value.trim() : value;
    if (type === "number" && (!numericCell.test(next) || !Number.isFinite(Number(next)))) {
      setError(label("请输入有效数字。", "Enter a valid number."));
      return Promise.resolve(false);
    }
    const node = editor.current;
    const owner = node.ownerDocument;
    const ownsFocus = node.contains(owner.activeElement);
    const shouldRestoreFocus = () => focusCell && ownsFocus
      && (node.contains(owner.activeElement) || owner.body === owner.activeElement);
    const finish = (applied) => {
      if (applied) finished.current = true;
      else setError(label("此编辑超出工作簿限制。", "This edit exceeds the workbook's limits."));
      return applied;
    };
    try {
      const result = onCommit(next, move, shouldRestoreFocus, relatedTarget);
      if (!(result instanceof Promise)) return Promise.resolve(finish(result));
      setBusy(true);
      committing.current = result.then(finish).catch((failure) => {
        setError(failure?.message ?? String(failure));
        return false;
      }).finally(() => {
        committing.current = null;
        setBusy(false);
      });
      return committing.current;
    } catch (failure) {
      setError(failure?.message ?? String(failure));
      return Promise.resolve(false);
    }
  }

  function cancel() {
    finished.current = true;
    onCancel();
  }

  const controlLabel = formula ? label("单元格内容或公式", "Cell value or formula")
    : label(`编辑单元格 ${address}`, `Edit cell ${address}`);
  return <div ref={editor} className={`taoffice-excel-edit${formula ? " taoffice-excel-formula-edit" : ""}`}
    data-testid={editing ? "taoffice-excel-cell-editor" : undefined}
    data-edit-place={editing ? (formula ? "formula" : "cell") : undefined}
    onBlur={(event) => {
      if (!event.currentTarget.contains(event.relatedTarget) && !formulaPoint?.keepDraft(event.relatedTarget)) {
        void commit(null, false, event.relatedTarget);
      }
    }}>
    {formula && <div className="taoffice-excel-formula-actions" data-editing={editing}>
      <IconButton className="taomni-btn" data-variant="ghost" data-testid="taoffice-excel-formula-cancel"
        label={label("取消单元格编辑", "Cancel cell edit")} hint={label("取消单元格编辑 (Esc)", "Cancel cell edit (Esc)")}
        disabled={!editing || busy || !editable}
        onPointerDown={(event) => event.preventDefault()} onClick={cancel}>
        <X size={14} aria-hidden="true" />
      </IconButton>
      <IconButton className="taomni-btn" data-variant="ghost" data-testid="taoffice-excel-formula-commit"
        label={label("提交单元格编辑", "Commit cell edit")} hint={label("提交单元格编辑", "Commit cell edit")}
        disabled={!editing || busy || !editable}
        onPointerDown={(event) => event.preventDefault()} onClick={() => void commit()}>
        <Check size={14} aria-hidden="true" />
      </IconButton>
      <span aria-hidden="true" className="taoffice-excel-formula-mark">ƒx</span>
    </div>}
    <input ref={field} className="taomni-input" data-testid={formula ? "taoffice-excel-formula" : "taoffice-excel-input"}
      aria-label={controlLabel} aria-invalid={!!error} autoComplete="off" spellCheck={false}
      aria-describedby={error ? errorId : undefined}
      maxLength={type === "input" ? 32767 : 960} value={value} readOnly={!editable || busy}
      onFocus={editable && !editing ? onStart : undefined}
      onCompositionStart={() => formulaPoint?.onComposition(true)}
      onCompositionEnd={() => formulaPoint?.onComposition(false)}
      aria-busy={busy} onChange={(event) => {
        if (!editable || committing.current) return;
        onChange(event.target.value);
        setError("");
      }}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || event.keyCode === 229) return;
        if (!editing) {
          if (formula && event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            onCancel();
          }
          return;
        }
        if (!committing.current && formulaPoint?.onKeyDown(event)) {
          event.preventDefault();
          event.stopPropagation();
          return;
        }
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
          cancel();
        } else {
          commit(event);
        }
      }} />
    {formula && onCycleReference && <IconButton className="taomni-btn taoffice-excel-reference-toggle" data-variant="ghost"
      data-testid="taoffice-excel-reference-toggle"
      label={label("切换引用类型", "Cycle reference type")}
      disabled={busy}
      hint={platform === "macos" ? label("切换引用类型（⌘T 或 F4）", "Cycle reference type (⌘T or F4)")
        : label("切换引用类型 (F4)", "Cycle reference type (F4)")}
      onPointerDown={(event) => event.preventDefault()} onClick={onCycleReference}>
      <LockKeyhole size={14} aria-hidden="true" />
    </IconButton>}
    {error && <span id={errorId} role="alert" data-testid="taoffice-excel-input-error">{error}</span>}
  </div>;
}
