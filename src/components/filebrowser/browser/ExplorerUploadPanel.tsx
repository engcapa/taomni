import { useEffect, useRef, useState } from "react";
import { useLocale, useT } from "../../../lib/i18n";
import { basename, sftpStat, type FileEntry } from "../../../lib/sftp";
import { useSftpStore } from "../../../stores/sftpStore";
import { Button } from "../../ui/Button";
import type { SftpPendingUploadRequest } from "./types";

interface Props {
  sessionId: string;
  request?: SftpPendingUploadRequest | null;
  upload: (entry: FileEntry, directory: string) => Promise<void>;
  onHandled?: (id: number) => void;
}

// Explorer search results can span several directories. Keep the original paths
// together in the local pane without changing the user's normal listing or filters.
// Keep selection and in-flight ownership above the resizable group, which
// remounts both panes when the user switches orientation.
export function useExplorerUploadPanel({ sessionId, request, upload, onHandled }: Props) {
  const { locale } = useLocale();
  const zh = locale === "zh-CN";
  const t = useT();
  const session = useSftpStore((state) => state.sessions[sessionId]);
  const remote = session?.remote;
  const batch = request?.remoteDir === null ? request : null;
  const [selected, setSelected] = useState(() => new Set(batch?.paths));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const active = useRef<SftpPendingUploadRequest | null>(null);
  const claimed = useRef(false);
  useEffect(() => {
    active.current = batch;
    claimed.current = false;
    if (batch) {
      setSelected(new Set(batch.paths));
      setBusy(false);
      setError("");
    }
    return () => { active.current = null; };
  }, [batch]);

  if (!batch) return null;
  const { paths, id } = batch;
  const isActive = () => active.current === batch;

  function cancel() {
    active.current = null;
    onHandled?.(id);
  }

  const ready = session?.attached && !session.attaching && remote?.path && !remote.loading && !remote.error;
  async function submit() {
    if (!ready || !selected.size || claimed.current || !isActive()) return;
    claimed.current = true;
    setBusy(true);
    setError("");
    const destination = remote.path;
    try {
      // Validate the entire selection before starting any transfer. The user
      // may have deleted a source while browsing the server.
      const entries: FileEntry[] = [];
      for (const path of paths) {
        if (!selected.has(path)) continue;
        const entry = await sftpStat(sessionId, path, "local");
        if (!isActive()) return;
        if (entry.fileType !== "file" && entry.fileType !== "dir") {
          throw new Error(zh ? `不支持的文件类型：${path}` : `Unsupported file type: ${path}`);
        }
        entries.push(entry);
      }
      const current = useSftpStore.getState().sessions[sessionId];
      if (!current?.attached || current.remote.loading || current.remote.error || current.remote.path !== destination) {
        throw new Error(zh ? "目标目录已更改，请重新确认。" : "Destination changed. Confirm the folder again.");
      }
      for (const entry of entries) {
        if (!isActive()) return;
        await upload(entry, destination);
        // A later failure must not offer already queued paths for retry.
        if (isActive()) setSelected((previous) => {
          const next = new Set(previous);
          next.delete(entry.path);
          return next;
        });
      }
      if (isActive()) onHandled?.(id);
    } catch (reason) {
      if (!isActive()) return;
      claimed.current = false;
      setBusy(false);
      setError(t("fileBrowser.statusUploadFailed", { error: String(reason) }));
    }
  }

  return <div data-testid="sftp-local-pane" className="flex h-full min-h-0 flex-col gap-2 overflow-auto p-2 text-ui-body">
    <div className="font-semibold" data-testid="sftp-explorer-prompt">
      {zh ? "本地文件 · 请在远程面板打开目标目录" : "Local files · Open the destination in the remote pane"}
    </div>
    <div className="min-h-6 flex-1 overflow-auto" data-testid="sftp-local-list">
      {paths.map((path) => <label key={path} title={path}
        className="flex min-h-6 cursor-pointer items-center gap-2 rounded px-1 hover:bg-[var(--taomni-hover)]">
        <input type="checkbox" className="taomni-checkbox shrink-0" data-testid="sftp-explorer-item"
          checked={selected.has(path)} disabled={busy} onChange={() => setSelected((previous) => {
            const next = new Set(previous);
            if (next.has(path)) next.delete(path);
            else next.add(path);
            return next;
          })} />
        <span className="shrink-0 max-w-[60%] truncate">{basename(path)}</span>
        <span className="truncate text-ui-small text-[var(--taomni-text-muted)]">{path}</span>
      </label>)}
    </div>
    {error && <p role="alert" className="break-all text-ui-danger">{error}</p>}
    <div className="text-ui-small" role="status">
      <p className="truncate font-mono" title={remote?.path} data-testid="sftp-explorer-destination">
        {ready ? remote.path : (zh ? "请等待目标目录加载成功" : "Waiting for a valid remote folder")}
      </p>
      {selected.size ? (zh ? "同名文件可能被覆盖。" : "Matching files may be overwritten.")
        : (zh ? "请至少选择一项。" : "Select at least one item.")}
    </div>
    <div className="flex flex-wrap justify-end gap-2">
      <Button data-testid="sftp-explorer-cancel" onClick={cancel}>
        {busy ? (zh ? "停止后续上传" : "Stop remaining uploads") : t("common.cancel")}
      </Button>
      <Button variant="primary" data-testid="sftp-explorer-upload" busy={busy}
        disabled={!ready || !selected.size} onClick={() => void submit()}>
        {zh ? `上传到此目录（${selected.size}）` : `Upload here (${selected.size})`}
      </Button>
    </div>
  </div>;
}
