import { WorkspaceFileSlot } from "../../../crates/taomni-plugin-api/frontend/ui/WorkspaceFileSlot.js";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { pdfWorkspace } from "./pdfWorkspace.js";

const { React, i18n } = globalThis.__taomniHost;
export function PdfWorkspaceDocument({ pdfSurface, document: source, active }) {
  const { locale } = i18n.useLocale();
  const languages = i18n.useDocumentLanguages?.() ?? locale;
  const handle = React.useRef(null);
  const [retry, setRetry] = React.useState(0);
  const [status, setStatus] = React.useState({ phase: "opening" });
  React.useEffect(() => {
    const entry = pdfWorkspace(pdfSurface).attach(source, setStatus);
    handle.current = entry;
    return () => { entry.close(); handle.current = null; };
  }, [pdfSurface, source, retry]);
  React.useEffect(() => { handle.current?.language(languages); }, [languages, pdfSurface, source, retry]);
  React.useEffect(() => { handle.current?.select(active); }, [active, pdfSurface, source, retry]);
  return <div className="pdf-workspace-document">
    <WorkspaceFileSlot embedded />
    {status.phase === "opening" && <span role="status">{locale === "zh-CN" ? "正在打开…" : "Opening…"}</span>}
    {["error", "failed"].includes(status.phase) && <div role="alert">
      {status.message}
      <Button onClick={() => status.phase === "failed" ? setRetry((n) => n + 1) : void handle.current?.retrySave()}>
        {locale === "zh-CN" ? "重试" : "Retry"}
      </Button>
    </div>}
  </div>;
}
