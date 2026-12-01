import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal.tsx";
import { workbookRangeAddress } from "./workbookTables.js";

const { React } = globalThis.__taomniHost;

export function WorkbookTableDialog({ request, label, onApply, onClose }) {
  const form = React.useId();
  const mounted = React.useRef(false);
  const pending = React.useRef(false);
  const [name, setName] = React.useState("");
  const [busy, setBusy] = React.useState(false);
  const [error, setError] = React.useState("");

  React.useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  async function submit(event) {
    event.preventDefault();
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setError("");
    try {
      const result = await onApply(request, name);
      if (!mounted.current) return;
      if (!result) throw new Error(label("工作表已更改。请重新选择区域。", "The worksheet changed. Select the range again."));
      onClose(result.name);
    } catch (reason) {
      if (mounted.current) setError(reason?.message ?? String(reason));
    } finally {
      pending.current = false;
      if (mounted.current) setBusy(false);
    }
  }

  function cancel() { if (!pending.current) onClose(); }

  return <Modal title={label("创建表格", "Create table")} testId="taoffice-excel-table-dialog"
    initialFocus='[data-testid="taoffice-excel-table-name"]' returnFocus={request.opener} onCancel={cancel}
    footer={<>
      <Button data-testid="taoffice-excel-table-cancel" disabled={busy} onClick={cancel}>{label("取消", "Cancel")}</Button>
      <Button data-testid="taoffice-excel-table-create" type="submit" form={form} variant="primary" busy={busy}>
        {label("创建", "Create")}
      </Button>
    </>}>
    <form id={form} className="taoffice-excel-table-form" onSubmit={(event) => void submit(event)}>
      <p>{label("数据区域", "Data range")} <strong data-testid="taoffice-excel-table-range">
        {workbookRangeAddress(request.start, request.end)}
      </strong></p>
      <label>{label("表格名称", "Table name")}
        <DocumentTextInput className="taomni-input" data-testid="taoffice-excel-table-name" value={name} onEdit={setName}
          maxLength={255} readOnly={busy} placeholder={label("自动命名", "Automatic name")} />
      </label>
      <p>{label("选区首行用作列标题。", "The first row of the selection supplies the column headings.")}</p>
      {error && <p role="alert" data-testid="taoffice-excel-table-error">{error}</p>}
    </form>
  </Modal>;
}
