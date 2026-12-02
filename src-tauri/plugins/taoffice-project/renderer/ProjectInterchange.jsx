import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import { DEFAULT_OFFICE_OPEN_MIB } from "../../../crates/taomni-plugin-api/frontend/taofficeLimits.ts";
import { exportProjectWorkbook } from "./projectWorkbook.js";
import { importProjectWorkbook } from "./readProjectWorkbook.js";
import { exportMpp } from "./projectImport.js";

const { React } = globalThis.__taomniHost;
const { useEffect, useRef, useState } = React;

export function ProjectInterchange({ source, api, snapshot, importProject, dirty, saving, model, label }) {
  const [mode, setMode] = useState(null);
  const [opener, setOpener] = useState(null);
  const [preview, setPreview] = useState(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [result, setResult] = useState("");
  const operation = useRef(null);
  const mppAvailable = source.platform === "windows" && source.chooseProjectWorkbook
    && source.copyExtensions?.includes("mpp");
  const disabled = saving || busy;

  useEffect(() => () => operation.current?.abort(), []);

  function open(action, trigger) {
    setOpener(trigger);
    setError("");
    setResult("");
    setPreview(null);
    setMode(action);
  }

  function close() {
    operation.current?.abort();
    operation.current = null;
    setMode(null);
    setPreview(null);
    setBusy(false);
    setError("");
  }

  async function run(action) {
    if (operation.current) return;
    const controller = new AbortController();
    operation.current = controller;
    setBusy(true);
    setError("");
    try {
      await action(controller.signal);
    } catch (failure) {
      if (!controller.signal.aborted) setError(failure?.message ?? String(failure));
    } finally {
      if (operation.current === controller) {
        operation.current = null;
        setBusy(false);
      }
    }
  }

  async function prepareFile(file, signal) {
    signal.throwIfAborted();
    if (!file) return;
    const limit = source.maxOpenBytes ?? DEFAULT_OFFICE_OPEN_MIB * 1024 * 1024;
    if (file.size > limit || !file.name.toLowerCase().endsWith(".xlsx")) {
      const mib = limit / (1024 * 1024);
      throw new Error(label(`请选择 ${mib} MiB 以内的 .xlsx 工作簿。`, `Choose an .xlsx workbook up to ${mib} MiB.`));
    }
    const data = await file.arrayBuffer();
    signal.throwIfAborted();
    const project = importProjectWorkbook(new Uint8Array(data));
    setPreview({ project, filename: file.name });
  }

  function saveWorkbook() {
    void run(async (signal) => {
      const current = snapshot();
      const extension = mode === "mpp" ? "mpp" : "xlsx";
      const bytes = extension === "mpp" ? await exportMpp(api, current, signal) : exportProjectWorkbook(current);
      signal.throwIfAborted();
      const path = await source.saveCopy(bytes, { extension });
      if (!path || signal.aborted) return;
      setResult(label(`已导出 ${current.tasks.length} 项任务 · ${path}`, `Exported ${current.tasks.length} tasks · ${path}`));
      close();
    });
  }

  function acceptImport() {
    if (!preview) return;
    try {
      importProject(preview.project);
      setResult(label(`已导入 ${preview.project.tasks.length} 项任务 · ${preview.filename}`,
        `Imported ${preview.project.tasks.length} tasks · ${preview.filename}`));
      close();
    } catch (failure) {
      setError(failure?.message ?? String(failure));
    }
  }

  const isImport = mode === "import";
  const nativePicker = source.chooseProjectWorkbook;
  const chooseSelector = nativePicker ? '[data-testid="taoffice-project-workbook-choose"]'
    : '[data-testid="taoffice-project-workbook-file"]';
  const cancel = label("取消", "Cancel");
  return <>
    <Button data-testid="taoffice-project-excel-import" onClick={(event) => open("import", event.currentTarget)}
      disabled={disabled}>{label("导入 Excel…", "Import Excel…")}</Button>
    <Button data-testid="taoffice-project-excel-export" onClick={(event) => open("export", event.currentTarget)}
      disabled={disabled || !model} aria-describedby={!model ? "taoffice-project-export-unavailable" : undefined}
    >{label("导出 Excel…", "Export Excel…")}</Button>
    {mppAvailable && <Button data-testid="taoffice-project-mpp-export" disabled={disabled}
      onClick={(event) => open("mpp", event.currentTarget)}>{label("导出 MPP…", "Export MPP…")}</Button>}
    {!model && <span id="taoffice-project-export-unavailable" role="status">
      {label("导出 Excel 需要有效的项目排程。", "Excel export requires a valid project schedule.")}
    </span>}
    {result && <output className="taoffice-project-exchange-result" data-testid="taoffice-project-exchange-result" role="status">{result}</output>}
    {mode && <Modal title={isImport ? label("导入 Excel 工作簿", "Import Excel workbook")
      : mode === "mpp" ? label("导出 Microsoft Project 文件", "Export Microsoft Project file")
      : label("导出 Excel 工作簿", "Export Excel workbook")}
      testId="taoffice-project-exchange-dialog" returnFocus={opener} onCancel={busy && !isImport ? () => {} : close}
      initialFocus={isImport ? chooseSelector : '[data-testid="taoffice-project-exchange-confirm"]'}
      footer={<>
        <Button disabled={busy && !isImport} onClick={close} data-testid="taoffice-project-exchange-cancel">{cancel}</Button>
        <Button variant="primary" busy={busy} type="button" data-testid="taoffice-project-exchange-confirm"
          disabled={isImport && !preview} onClick={isImport ? acceptImport : saveWorkbook}
        >{isImport ? label("导入工作簿", "Import workbook") : label("选择保存位置…", "Choose save location…")}</Button>
      </>}>
      {isImport ? <>
        <ol className="taoffice-project-exchange-steps">
          <li aria-current={!preview ? "step" : undefined}>{label("选择工作簿", "Select workbook")}</li>
          <li aria-current={preview ? "step" : undefined}>{label("检查并应用排程", "Review and apply schedule")}</li>
        </ol>
        {nativePicker ? <Button data-testid="taoffice-project-workbook-choose" busy={busy}
          onClick={() => { void run(async (signal) => {
            const file = await nativePicker();
            if (file && !signal.aborted) setPreview(null);
            await prepareFile(file, signal);
          }); }}
        >{label("浏览…", "Browse…")}</Button>
          : <input type="file" accept=".xlsx" className="taomni-input" data-testid="taoffice-project-workbook-file"
              aria-label={label("Excel 工作簿", "Excel workbook")} disabled={busy} onChange={(event) => {
                const file = event.target.files?.[0];
                event.target.value = "";
                setPreview(null);
                void run((signal) => prepareFile(file, signal));
              }} />}
        {preview && <p role="status" data-testid="taoffice-project-workbook-preview">
          {preview.filename} · {preview.project.title} · {label(`${preview.project.tasks.length} 项任务`, `${preview.project.tasks.length} tasks`)}
        </p>}
        {preview && dirty && <p>{label("导入会替换当前视图中的未保存更改。",
          "Import replaces unsaved changes in this view.")}</p>}
      </> : mode === "mpp" ? <p>{label("使用本机的 Microsoft Project 桌面版导出当前项目。",
        "Export the current schedule using the installed copy of Microsoft Project desktop.")}</p> : <p>{label("导出整个当前项目，包括任务表、依赖和甘特图。",
        "Export the entire current project with its editable tasks, dependencies and Gantt timeline.")}</p>}
      {error && <p role="alert" data-testid="taoffice-project-exchange-error">{error}</p>}
    </Modal>}
  </>;
}
