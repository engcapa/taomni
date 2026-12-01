import { useId, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { selectSaveFilePath, selectUploadFile } from "../../lib/ipc";
import { openFile } from "../../lib/openFile";
import { archiveExtractionActive, startArchiveCompression, type ArchiveCompressionFormat, type ArchiveEntry } from "../../lib/openFile/archive";
import { archiveFolderName } from "../../lib/openFile/archiveFormats";
import { basename, parentPath } from "../../lib/sftp";
import { ModalSurface } from "../ui/ModalSurface";
import { ArchiveExtractionPanel } from "./ArchiveExtractionPanel";
import { useArchiveExtraction } from "./useArchiveExtraction";
import { useViewerLabels } from "./viewerLabels";
import "./archiveViewer.css";

interface ArchiveSource {
  path: string;
  entries: ArchiveEntry[];
  format: ArchiveCompressionFormat;
}

interface ArchiveCompressionOptions {
  owner: string;
  active: boolean;
  source?: ArchiveSource;
  initial: string[];
  workspaceId?: string;
}

export function useArchiveCompression({ owner, active, source, initial, workspaceId }: ArchiveCompressionOptions) {
  const label = useViewerLabels();
  const opener = useRef<HTMLButtonElement>(null);
  const focusFrom = useRef<HTMLElement>(null);
  const [plan, setPlan] = useState<{ owner: string; source?: ArchiveSource; additions: string[] }>();
  const job = useArchiveExtraction(owner, active && !!owner, true);
  const consuming = job.job && (archiveExtractionActive(job.job.phase) || job.job.canResume);
  const open = !!plan && plan.owner === owner;
  const controls = {
    ref: opener,
    disabled: !owner || !job.ready || !!consuming || !!job.pending,
    onClick: () => setPlan({ owner, source, additions: initial }),
  };
  const output = job.job?.output;

  const body = <>
    {open && <ArchiveCompressionDialog source={plan.source} initial={plan.additions} owner={owner} opener={opener.current}
      close={() => setPlan(undefined)} start={(request) => {
        focusFrom.current = opener.current;
        setPlan(undefined);
        void job.run("start", () => startArchiveCompression(owner, request));
      }} />}
    {job.error && <p className="fv-banner warn" role="alert" data-testid="archive-compression-error">{job.error}</p>}
    <ArchiveExtractionPanel compression path={owner} extraction={job} fallback={opener} focusFrom={focusFrom} />
    {output && <button type="button" className="taomni-btn" data-testid="archive-compression-open" onClick={async () => {
      try { await openFile({ path: output }, { context: "explorer-command", mode: "taomni", workspaceId }); }
      catch (error) { void job.run("start", async () => { throw error; }); }
    }}>{label("打开归档", "Open archive")}</button>}
  </>;
  return { controls, body };
}

function ArchiveCompressionDialog({ source, owner, initial, opener, close, start }: {
  source?: ArchiveSource;
  owner: string;
  initial: string[];
  opener: HTMLElement | null;
  close: () => void;
  start: (request: Parameters<typeof startArchiveCompression>[1]) => void;
}): ReactNode {
  const label = useViewerLabels();
  const titleId = useId();
  const reasonId = useId();
  const [format, setFormat] = useState<ArchiveCompressionFormat>(source?.format ?? "zip");
  const [additions, setAdditions] = useState(initial);
  const [removals, setRemovals] = useState(new Set<number>());
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const dialog = useRef<HTMLDivElement>(null);
  const allowed = !!source || additions.length > 0;

  async function chooseFiles() {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      const files = await selectUploadFile();
      setAdditions((current) => [...new Set([...current, ...files])]);
    } catch (reason) { setError(String(reason)); }
    finally { setBusy(false); }
  }

  async function submit() {
    if (busy || !allowed) return;
    setBusy(true);
    setError("");
    const suggested = source ? `${archiveFolderName(basename(source.path))} - copy.${format}` : `Archive.${format}`;
    try {
      const directory = source ? parentPath(source.path) : owner;
      const destination = await selectSaveFilePath(suggested, `${directory}/`);
      if (destination && dialog.current?.isConnected) start({ source: source?.path, additions,
        removals: source?.entries.filter(({ index }) => removals.has(index)) ?? [], destination, format });
    } catch (reason) { setError(String(reason)); }
    finally { setBusy(false); }
  }

  return createPortal(<ModalSurface className="taomni-modal archive-compression-dialog" role="dialog"
    aria-labelledby={titleId} data-testid="archive-compression-dialog" returnFocus={opener}
    initialFocus={source ? '[data-testid="archive-compression-add"]' : '[data-testid="archive-compression-format"]'}
    onCancel={() => { if (!busy) close(); }}>
    <div ref={dialog}>
      <form onSubmit={(event) => { event.preventDefault(); void submit(); }}>
        <h3 id={titleId}>{source ? label("另存归档副本", "Save archive copy") : label("新建归档", "New archive")}</h3>
        {!source && <label>{label("格式", "Format")}
          <select className="taomni-input" data-testid="archive-compression-format" disabled={busy}
            value={format} onChange={(event) => setFormat(event.target.value === "7z" ? "7z" : "zip")}>
            <option value="zip">ZIP</option>
            <option value="7z">7z</option>
          </select>
        </label>}
        <button type="button" className="taomni-btn" data-testid="archive-compression-add" disabled={busy}
          onClick={() => void chooseFiles()}>{label("添加文件…", "Add files…")}</button>
        {!allowed && <p id={reasonId}>{label("添加要压缩的文件。", "Add files to compress.")}</p>}
        {additions.length > 0 && <ul className="archive-compression-members" aria-label={label("新增文件", "Files to add")}>
          {additions.map((path) => <li key={path}>
            <label><input type="checkbox" checked disabled={busy} data-testid="archive-compression-include"
              onChange={() => setAdditions((current) => current.filter((item) => item !== path))} />{basename(path)}</label>
          </li>)}
        </ul>}
        {!!source?.entries.length && <fieldset>
          <legend>{label("从副本移除", "Remove from copy")}</legend>
          <ul className="archive-compression-members">
            {source.entries.map((entry) => <li key={entry.index}>
              <label><input type="checkbox" data-testid="archive-compression-remove" data-name={entry.name}
                checked={removals.has(entry.index)} disabled={busy} onChange={(event) => {
                  const selected = event.target.checked;
                  setRemovals((current) => {
                    const next = new Set(current);
                    if (selected) next.add(entry.index);
                    else next.delete(entry.index);
                    return next;
                  });
                }} />{entry.name}</label>
            </li>)}
          </ul>
        </fieldset>}
        {error && <p role="alert">{error}</p>}
        <footer>
          <button type="button" className="taomni-btn" disabled={busy} data-testid="archive-compression-close"
            onClick={close}>{label("取消", "Cancel")}</button>
          <button type="submit" className="taomni-btn" data-primary="true" data-testid="archive-compression-submit"
            disabled={busy || !allowed} aria-busy={busy} aria-describedby={!allowed ? reasonId : undefined}>
            {source ? label("另存副本…", "Save copy…") : label("创建…", "Create…")}
          </button>
        </footer>
      </form>
    </div>
  </ModalSurface>, document.body);
}
