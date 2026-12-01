import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal.tsx";

const { React } = globalThis.__taomniHost;

export function WorkbookPivotDialog({ request, label, onLoad, onApply, onClose }) {
  const form = React.useId();
  const mounted = React.useRef(false);
  const pending = React.useRef(false);
  const first = React.useRef(null);
  const cancelButton = React.useRef(null);
  const [options, setOptions] = React.useState(null);
  const [group, setGroup] = React.useState(0);
  const [value, setValue] = React.useState(1);
  const [destination, setDestination] = React.useState("");
  const [busy, setBusy] = React.useState(false);
  const [error, setError] = React.useState("");

  React.useEffect(() => {
    let current = true;
    mounted.current = true;
    void onLoad(request).then((result) => {
      if (!current) return;
      setOptions(result);
      setDestination(result.destination);
    }).catch((reason) => { if (current) setError(reason?.message ?? String(reason)); });
    return () => { current = false; mounted.current = false; };
  }, [request]);

  React.useLayoutEffect(() => {
    if (options && cancelButton.current?.ownerDocument.activeElement === cancelButton.current) first.current?.focus();
  }, [options]);

  async function submit(event) {
    event.preventDefault();
    if (!options || pending.current || group === value || !destination.trim()) return;
    pending.current = true;
    setBusy(true);
    setError("");
    try {
      const result = await onApply(request, { group, value, destination });
      if (!mounted.current) return;
      if (!result) throw new Error(label("工作表已更改。请重新选择表格。", "The worksheet changed. Select the table again."));
      onClose(result.name);
    } catch (reason) {
      if (mounted.current) setError(reason?.message ?? String(reason));
    } finally {
      pending.current = false;
      if (mounted.current) setBusy(false);
    }
  }

  function cancel() { if (!pending.current) onClose(); }

  return <Modal title={label("创建透视表", "Create PivotTable")} testId="taoffice-excel-pivot-dialog"
    initialFocus='[data-testid="taoffice-excel-pivot-cancel"]' returnFocus={request.opener} onCancel={cancel}
    footer={<>
      <Button ref={cancelButton} data-testid="taoffice-excel-pivot-cancel" disabled={busy} onClick={cancel}>
        {label("取消", "Cancel")}
      </Button>
      <Button data-testid="taoffice-excel-pivot-create" type="submit" form={form} variant="primary" busy={busy}
        disabled={!options || group === value || !destination.trim()}>{label("创建", "Create")}</Button>
    </>}>
    <form id={form} className="taoffice-excel-table-form" onSubmit={(event) => void submit(event)}>
      {!options && !error && <p role="status">{label("正在读取表格列…", "Reading table columns…")}</p>}
      {options && <>
        <p>{label("数据区域", "Data range")} <strong data-testid="taoffice-excel-pivot-source">{options.source}</strong></p>
        <label>{label("行分组", "Group rows by")}
          <select ref={first} className="taomni-input" data-testid="taoffice-excel-pivot-group" value={group}
            disabled={busy} onChange={(event) => setGroup(Number(event.currentTarget.value))}>
            {options.headers.map((name, index) => <option key={index} value={index}>{name}</option>)}
          </select>
        </label>
        <label>{label("汇总金额列", "Sum values from")}
          <select className="taomni-input" data-testid="taoffice-excel-pivot-value" value={value}
            disabled={busy} onChange={(event) => setValue(Number(event.currentTarget.value))}>
            {options.headers.map((name, index) => <option key={index} value={index}>{name}</option>)}
          </select>
        </label>
        <label>{label("当前工作表的目标单元格", "Destination cell on this sheet")}
          <DocumentTextInput className="taomni-input" data-testid="taoffice-excel-pivot-destination" value={destination}
            onEdit={setDestination} maxLength={12} readOnly={busy} />
        </label>
      </>}
      {error && <p role="alert" data-testid="taoffice-excel-pivot-error">{error}</p>}
    </form>
  </Modal>;
}
