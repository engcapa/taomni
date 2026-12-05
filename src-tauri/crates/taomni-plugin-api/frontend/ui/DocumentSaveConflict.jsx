import { Button } from "./Button";
import { Modal } from "./Modal";

const { React } = globalThis.__taomniHost;

export function DocumentSaveConflict({ label, source, returnFocus, saveCopy, saveError, onDismiss }) {
  const [pending, setPending] = React.useState("");
  const [error, setError] = React.useState("");
  const busy = React.useRef(false);

  async function choose(action, operate) {
    if (busy.current) return;
    busy.current = true;
    setPending(action);
    setError("");
    try {
      if (await operate() !== false) onDismiss();
    } catch (failure) {
      setError(failure?.message ?? String(failure));
    } finally {
      busy.current = false;
      setPending("");
    }
  }

  return <Modal title={label("磁盘版本已更改", "The disk version has changed")}
    testId="taoffice-document-save-conflict" initialFocus='[data-testid="taoffice-document-conflict-view"]'
    returnFocus={returnFocus}
    onCancel={() => { if (!busy.current) onDismiss(); }}
    footer={<>
      <Button data-testid="taoffice-document-conflict-view" disabled={!!pending}
        busy={pending === "view"} onClick={() => void choose("view", source.openDiskVersion)}>
        {label("查看磁盘版本", "View disk version")}
      </Button>
      <Button data-testid="taoffice-document-conflict-copy" variant="primary" disabled={!!pending}
        busy={pending === "copy"} onClick={() => void choose("copy", saveCopy)}>
        {label("另存副本…", "Save a copy…")}
      </Button>
    </>}>
    <p>{source.name}</p>
    <p>{label("当前编辑仍保留在这个标签页。", "Your edits remain in this tab.")}</p>
    {pending && <p role="status">{pending === "view"
      ? label("正在读取磁盘版本…", "Reading the disk version…")
      : label("正在保存副本…", "Saving the copy…")}</p>}
    {(error || saveError) && <p role="alert">{error || saveError}</p>}
  </Modal>;
}
