import { WorkspaceFileSlot } from "../../../crates/taomni-plugin-api/frontend/ui/WorkspaceFileSlot.js";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { pdfWorkspace } from "./pdfWorkspace.js";

const { React, i18n } = globalThis.__taomniHost;
export function PdfWorkspaceDocument({ pdfSurface, document: source, active = true }) {
  const { locale } = i18n.useLocale();
  const languages = i18n.useDocumentLanguages?.() ?? locale;
  const handle = React.useRef(null);
  const [retry, setRetry] = React.useState(0);
  const [{ phase, message, openError, draftError }, setStatus] = React.useState({ phase: "opening" });
  React.useEffect(() => {
    const entry = pdfWorkspace(pdfSurface).attach(source, (status) => setStatus((previous) => ({ ...previous, ...status })));
    handle.current = entry;
    return () => { entry.close(); handle.current = null; };
  }, [pdfSurface, source, retry]);
  React.useEffect(() => { handle.current?.language(languages); }, [languages, pdfSurface, source, retry]);
  React.useEffect(() => { handle.current?.select(active); }, [active, pdfSurface, source, retry]);
  return <div className="pdf-workspace-document">
    <WorkspaceFileSlot embedded />
    {phase === "opening" && <span role="status">{locale === "zh-CN" ? "正在打开…" : "Opening…"}</span>}
    {openError && <p role="alert">{openError}</p>}
    {draftError && <p role="status" className="text-ui-danger px-2 py-1">
      {locale === "zh-CN" ? "未能自动保留草稿。" : "Could not keep the recovery draft automatically."} {draftError}
    </p>}
    {["error", "failed"].includes(phase) && <div role="alert">
      {message}
      <Button onClick={() => phase === "failed" ? setRetry((n) => n + 1) : void handle.current?.retrySave()}>
        {locale === "zh-CN" ? "重试" : "Retry"}
      </Button>
    </div>}
  </div>;
}
