import { useEffect, useRef, useState } from "react";
import { storage, type Folder } from "../../../lib/storage";
import { securityError } from "../../../lib/storageSecurity";
import { useT } from "../../../lib/i18n";
import { Button } from "../../ui/Button";

export function useLocation(connection: string, provider: string, immediate = false) {
  const [path, setPath] = useState<Folder[]>([]);
  const [requested, setRequested] = useState<Folder[] | null>(immediate ? [] : null);
  const [folders, setFolders] = useState<Folder[]>();
  const [failure, setFailure] = useState<unknown>();
  const version = useRef(0);
  useEffect(() => {
    if (!requested) return;
    const stamp = ++version.current;
    const timer = window.setTimeout(() => {
      void storage.folders(connection, requested.at(-1)?.token ?? "", provider).then((result) => {
        if (version.current !== stamp) return;
        setPath(requested);
        setFolders(result);
      }, (reason) => {
        if (version.current === stamp) setFailure(reason || "NETWORK");
      });
    }, 0);
    return () => { ++version.current; window.clearTimeout(timer); };
  }, [requested, connection, provider]);

  function browse(next: Folder[] | null) {
    ++version.current;
    setFailure(undefined);
    setFolders(undefined);
    if (!next) setPath([]);
    setRequested(next);
  }
  return { path, parent: path.at(-1)?.token ?? "", requested, folders, failure, browse };
}

export function LocationPicker({ location, disabled }: { location: ReturnType<typeof useLocation>; disabled: boolean }) {
  const t = useT();
  const { requested, folders, failure, path, browse } = location;
  if (!requested) return null;
  if (failure) return <div role="alert" className="space-y-2 text-ui-danger">
    <p>{securityError(t, failure)}</p>
    <Button data-testid="storage-retry-folders" onClick={() => browse([...requested])}>{t("centralStorage.refresh")}</Button>
  </div>;
  return <div className="space-y-2" aria-busy={!folders}>
    <div className="flex flex-wrap items-center gap-2">
      {path.length > 0 && <Button data-testid="storage-up" disabled={disabled || !folders}
        onClick={() => browse(path.slice(0, -1))}>{t("centralStorage.parent")}</Button>}
      <strong className="break-all">{[t("centralStorage.home"), ...path.map((f) => f.name)].join(" / ")}</strong>
    </div>
    <div className="taomni-scroll-y max-h-48 space-y-1 overflow-y-auto">
      {folders?.map((f) => <div key={f.token}><Button variant="link" data-testid="storage-folder" disabled={disabled}
        onClick={() => browse([...path, f])}><span className="whitespace-normal break-all">{f.name} · {f.token}</span>
      </Button></div>)}
      {folders?.length === 0 && <p className="text-[var(--taomni-text-muted)]">{t("centralStorage.emptyFolders")}</p>}
    </div>
  </div>;
}
