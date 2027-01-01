import { lazy, Suspense, useState } from "react";
import { CloudUpload } from "lucide-react";
import { useT } from "../../lib/i18n";
import { isUntitledKey } from "../../lib/openFile/pathIdentity";
import { useDocumentStore } from "../../stores/documentStore";
import { editorSnapshot } from "../settings/storage/editorText";
import type { OpenDocument } from "../settings/storage/StorageTextEditor";

const Editor = lazy(() => import("../settings/storage/StorageTextEditor").then((m) => ({ default: m.StorageTextEditor })));

export function NotepadDriveButton({ docKey }: { docKey: string }) {
  const t = useT();
  const [source, setSource] = useState<OpenDocument>();
  const ready = useDocumentStore((s) => {
    const doc = s.documents[docKey];
    return doc && !doc.loading && !doc.saving && !doc.large && !doc.truncated && !doc.error;
  });
  const label = t("centralStorage.toDrive");
  return <>
    <button data-testid="notepad-drive" type="button" className="np-tool-btn" title={label}
      aria-label={label} disabled={!ready} onClick={(event) => {
        const doc = useDocumentStore.getState().documents[docKey];
        if (!doc || doc.loading || doc.saving || doc.large || doc.truncated || doc.error) return;
        // Pin a copy now, never clear the dirty flag or rekey the local document.
        const path = isUntitledKey(doc.path) ? "" : doc.path.split(/[\\/]/).pop() ?? "";
        setSource({ path, target: event.currentTarget, snapshot: editorSnapshot(doc) });
      }}>
      <CloudUpload size={15} aria-hidden="true" />
    </button>
    {source && <Suspense fallback={<span role="status">{t("centralStorage.busy")}</span>}>
      <Editor source={source} close={() => setSource(undefined)} />
    </Suspense>}
  </>;
}
