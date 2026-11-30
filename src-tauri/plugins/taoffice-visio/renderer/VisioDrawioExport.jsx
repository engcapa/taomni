import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import { exportVisioDrawio } from "./visioDrawio.js";

const { React } = globalThis.__taomniHost;
const { useEffect, useRef, useState } = React;

export function VisioDrawioExport({ pages, pageIndex, connections, source, disabled, label }) {
  const [request, setRequest] = useState(null);
  const [scope, setScope] = useState("all");
  const [result, setResult] = useState(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const alive = useRef(true);
  const saving = useRef(false);
  const confirm = useRef(null);
  const form = React.useId();

  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);

  function open(event) {
    setResult(null);
    setError("");
    setScope("all");
    setRequest({ pages, pageIndex, connections, source, origin: event.currentTarget });
  }

  async function save(event) {
    event.preventDefault();
    if (!request || saving.current) return;
    saving.current = true;
    setBusy(true);
    setError("");
    let finished = false;
    try {
      const pages = request.pages.map((page, index) => ({ page, connections: request.connections[index] }));
      const selected = scope === "all" ? pages : [pages[request.pageIndex]];
      const { bytes, adjustments } = exportVisioDrawio(selected);
      const path = await request.source.saveCopy(bytes, { extension: "drawio" });
      if (path && alive.current) {
        finished = true;
        setResult({ path, adjustments });
        setRequest(null);
      }
    } catch (failure) {
      if (alive.current) setError(failure?.message ?? String(failure));
    } finally {
      saving.current = false;
      if (alive.current) {
        setBusy(false);
        if (!finished) requestAnimationFrame(() => {
          const button = confirm.current;
          const focused = button?.ownerDocument.activeElement;
          if (button && (focused === button.ownerDocument.body || focused === button.closest("dialog"))) button.focus();
        });
      }
    }
  }

  return <>
    <Button data-testid="taoffice-visio-export-drawio" onClick={open} disabled={disabled || busy}>
      {label("导出为 draw.io…", "Export as draw.io…")}
    </Button>
    {result && <p className="taoffice-visio-status" role="status" data-testid="taoffice-visio-drawio-result">
      {label("已导出 draw.io。", "Exported draw.io.")} {result.path}
      {!!result.adjustments.length && <span> {label("部分图形效果已简化，请在 draw.io 中核对。",
        "Some drawing effects were simplified. Review the result in draw.io.")}</span>}
    </p>}
    {request && <Modal title={label("导出 draw.io 图形", "Export draw.io diagram")}
      testId="taoffice-visio-drawio-dialog" initialFocus='[data-testid="taoffice-visio-drawio-scope"]'
      returnFocus={request.origin} onCancel={() => { if (!saving.current) setRequest(null); }}
      footer={<>
        <Button data-testid="taoffice-visio-drawio-cancel" disabled={busy} onClick={() => setRequest(null)}>
          {label("取消", "Cancel")}
        </Button>
        <Button ref={confirm} type="submit" form={form} variant="primary" busy={busy} data-testid="taoffice-visio-drawio-confirm">
          {busy ? label("正在导出…", "Exporting…") : label("导出", "Export")}
        </Button>
      </>}>
      <form id={form} onSubmit={(event) => { void save(event); }}>
        <label>{label("页面范围", "Pages")}{" "}
          <select className="taomni-input" data-testid="taoffice-visio-drawio-scope" value={scope} disabled={busy}
            onChange={(event) => setScope(event.target.value)}>
            <option value="all">{label(`全部 ${request.pages.length} 页`, `All ${request.pages.length} pages`)}</option>
            <option value="current">{label("当前页", "Current page")}</option>
          </select>
        </label>
        {error && <p role="alert" data-testid="taoffice-visio-drawio-error">{error}</p>}
      </form>
    </Modal>}
  </>;
}
