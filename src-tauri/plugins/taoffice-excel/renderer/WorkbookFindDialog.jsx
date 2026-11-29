import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";

const { React } = globalThis.__taomniHost;

export function WorkbookFindDialog({ editor, sheetId, cursor, label, returnFocus, onClose, onLocate, editable }) {
  const input = React.useRef(null);
  const running = React.useRef(false);
  const [query, setQuery] = React.useState("");
  const [replacement, setReplacement] = React.useState("");
  const [status, setStatus] = React.useState("");
  const [error, setError] = React.useState("");
  const [busy, setBusy] = React.useState("");

  async function run(action) {
    if (!query || running.current) return;
    running.current = true;
    setBusy(action);
    setError("");
    setStatus("");
    try {
      if (action === "replace") {
        const result = await editor.replaceText(sheetId, query, replacement);
        if (!result) throw new Error(label("无法替换工作表文本。", "Could not replace the worksheet text."));
        setStatus(label(`已替换 ${result.replaced} 个单元格。`, result.replaced === 1
          ? "Replaced text in 1 cell." : `Replaced text in ${result.replaced} cells.`));
      } else {
        const cell = await editor.findNext(sheetId, query, cursor);
        if (cell) {
          onLocate({ row: cell.row, column: cell.col });
          setStatus(label(`已定位到 ${cell.a1}。`, `Found in ${cell.a1}.`));
        } else {
          setStatus(label("未找到匹配内容。", "No matches found."));
        }
      }
    } catch (failure) {
      setError(failure.message);
    } finally {
      running.current = false;
      setBusy("");
    }
  }

  return <Modal title={label("查找和替换", "Find and Replace")} testId="taoffice-excel-find-dialog"
    initialFocus='[data-testid="taoffice-excel-find-input"]' returnFocus={returnFocus}
    onCancel={() => { if (!running.current) onClose(); }} footer={<>
      <Button data-testid="taoffice-excel-find-close" onClick={onClose} disabled={!!busy}>{label("关闭", "Close")}</Button>
      <Button data-testid="taoffice-excel-find-next" disabled={!!busy} busy={busy === "find"}
        onClick={() => query ? void run("find") : input.current?.focus()}>{label("查找下一个", "Find next")}</Button>
      {editable && <Button data-testid="taoffice-excel-replace-all" disabled={!!busy}
        variant="primary" busy={busy === "replace"}
        onClick={() => query ? void run("replace") : input.current?.focus()}>{label("全部替换", "Replace all")}</Button>}
    </>}>
    <div className="taoffice-excel-find-fields" onKeyDown={(event) => {
      if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229) return;
      event.preventDefault();
      void run("find");
    }}>
      <label>
        {label("查找内容", "Find what")}
        <input className="taomni-input" data-testid="taoffice-excel-find-input" type="text" ref={input}
          value={query} maxLength={512} readOnly={!!busy}
          onChange={(event) => { setQuery(event.target.value); setStatus(""); setError(""); }} />
      </label>
      {editable && <label>
        {label("替换为", "Replace with")}
        <input className="taomni-input" data-testid="taoffice-excel-replacement" type="text"
          value={replacement} readOnly={!!busy} maxLength={32767} onChange={(event) => setReplacement(event.target.value)} />
      </label>}
    </div>
    {status && <p role="status" data-testid="taoffice-excel-find-status">{status}</p>}
    {error && <p role="alert">{error}</p>}
  </Modal>;
}
