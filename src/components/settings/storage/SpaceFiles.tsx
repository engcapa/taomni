import { useStorageModule } from "../../../lib/useStorageModule";
import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import { confirmAppDialog, promptAppDialog } from "../../../lib/appDialogs";
import { storage, type Revision, type FileAction, type FileIndex, type StorageHealth, type Space } from "../../../lib/storage";
import { Button } from "../../ui/Button";
import { storageInput } from "./storageInput";
import type { Task } from "./StoragePanel";

import type { OpenDocument } from "./StorageTextEditor";
const Editor = lazy(() => import("./StorageTextEditor").then((m) => ({ default: m.StorageTextEditor })));

type Props = { links?: boolean; versions?: boolean; space: Space; health?: StorageHealth; serial: number; run: Task; disabled: boolean };
const stamp = (v: Revision) => new Date(v.created).toLocaleString() + " · " + v.id.slice(0, 8);

export function SpaceFiles({ links = true, versions = true, space, health, serial, run, disabled }: Props) {
  const t = useT();
  const activity = useStorageModule("files", true, space.id);
  const [editor, setEditor] = useState<OpenDocument>();
  const [downloads, setDownloads] = useState<{ id: string; version: string }[]>([]);
  const [files, setFiles] = useState<FileIndex>();
  const [drafts, setDrafts] = useState<Revision[]>([]);
  const [name, setName] = useState("");
  const [history, setHistory] = useState<{ object: string; versions: Revision[]; more: boolean }>();
  const [feedback, setFeedback] = useState("");
  const id = space.id;
  const refresh = useCallback(async () => {
    if (!space.available) {
      setFiles(undefined);
      setHistory(undefined);
      setDrafts(await storage.pending(id));
      setDownloads(await storage.downloads(id));
      return;
    }
    try {
      setDownloads(await storage.downloads(id));
      const data = await storage.list(id);
      setFiles(data);
      setDrafts(data.pending);
    } catch (error) {
      setFiles(undefined);
      setDrafts(await storage.pending(id).catch(() => []));
      throw error;
    } finally {
      setHistory(undefined);
    }
  }, [id, space.available]);

  // A background report can arrive while a foreground task owns the lock.
  // Defer it until the task ends. A failed probe must not discard open history.
  const handled = useRef<{ request: string; generation: string } | null>(null);
  const generation = health && (!health.error || health.heads.length) ? [health.pending, ...health.heads].join("/") : "";
  const displayed = files
    ? [drafts.length + downloads.length, ...files.heads.map((v) => v.id).sort()].join("/")
    : "";
  useEffect(() => {
    if (disabled || editor) return;
    const request = [id, space.available, serial].join("/");
    const previous = handled.current;
    handled.current = { request, generation };
    if (previous?.request === request &&
      (!generation || generation === previous.generation || generation === displayed)) return;
    void run(refresh);
  }, [serial, refresh, run, generation, disabled, editor, displayed, id, space.available]);

  function execute(action: FileAction, question?: string) {
    void run(async () => {
      if (question && !await confirmAppDialog({ message: question, danger: true })) return;
      setFeedback("");
      const copyOnly = action.kind === "export" || action.kind === "exportPending";
      try {
        const result = await storage.file(id, action);
        setFeedback(t(result?.queued ? "centralStorage.queuedFile" : "centralStorage.done"));
        if (action.kind === "import") setName("");
      } catch (error) {
        // A failed transfer can still have an encrypted local revision.
        if (action.kind === "export") setDownloads(await storage.downloads(id).catch(() => downloads));
        if (!copyOnly) setDrafts(await storage.pending(id).catch(() => drafts));
        throw error;
      }
      if (action.kind === "stopDownload") setDownloads(await storage.downloads(id));
      else if (action.kind === "discard" && !space.available) setDrafts(await storage.pending(id));
      else if (!copyOnly) await refresh();
    });
  }

  function loadHistory(object: string, more = false) {
    void run(async () => {
      const previous = more && history?.object === object ? history.versions : [];
      const result = await storage.history(id, object, previous.length);
      setHistory({ object, versions: [...previous, ...result.versions], more: result.more });
    });
  }

  function rename(v: Revision) {
    void run(async () => {
      const path = await promptAppDialog({ title: t("centralStorage.move"), label: t("centralStorage.name"), initialValue: v.path });
      if (!path || path === v.path) return;
      await storage.file(id, { kind: "update", object: v.object, path, parents: [v.id], change: { kind: "move" } });
      await refresh();
    });
  }

  const groups = new Map<string, Revision[]>();
  for (const v of space.available ? files?.heads ?? [] : []) groups.set(v.object, [...groups.get(v.object) ?? [], v]);
  function copy(v: Revision) {
    if (v.queued) return null;
    return <Button data-testid="storage-copy" disabled={disabled} onClick={() => execute({ kind: "export", object: v.object, version: v.id })}>{t("centralStorage.copy")}</Button>;
  }

  function edit(v: Revision, history: boolean) {
    if (v.deleted || (v.size ?? 0) > 4 * 1024 * 1024) return null;
    return <Button disabled={disabled} data-testid={history ? "storage-view-version" : "storage-edit-text"}
      onClick={(event) => setEditor({ target: event.currentTarget, path: v.path, cloud: { space, version: v, history } })}>
      {t("centralStorage.openText")}
    </Button>;
  }

  function probe(multipart: boolean) {
    void run(async () => {
      if (!await confirmAppDialog({ message: t("centralStorage.probeNote"), danger: true })) return;
      setFeedback("");
      const result = await storage.probe(id, multipart);
      setFeedback(t(result.sameFile && result.distinctVersions && result.historicalBytes && result.currentUnchanged ? "centralStorage.probeOk" : "centralStorage.probeFail"));
    });
  }

  return <div {...activity} className="space-y-3" data-testid="storage-files">
    <p>{t(space.protection === "encrypted" ? "centralStorage.privateHint" : "centralStorage.publicHint")}</p>
    {files?.offline && <p role="status" data-testid="storage-offline" className="text-ui-warning">{t("centralStorage.cachedFiles")}</p>}
    {space.available && <><label className="grid grid-cols-[125px_minmax(0,1fr)] items-center gap-2">{t("centralStorage.name")}
      <input data-testid="storage-name" value={name} className={storageInput} disabled={disabled} placeholder={t("centralStorage.originalName")} onChange={(e) => setName(e.target.value)} />
    </label>
    <Button data-testid="storage-save-as" variant="primary" disabled={disabled || !files} onClick={() => execute({ kind: "import", object: null, path: name, parents: [] })}>{t("centralStorage.upload")}</Button>
    <Button data-testid="storage-import-link" disabled={!links || disabled || !files} onClick={() => execute(
      { kind: "import", link: true, object: null, path: name, parents: [] }, t("centralStorage.importLinkHint"))}>
      {t("centralStorage.importLink")}
    </Button></>}
    {space.available && <Button data-testid="storage-new-text" disabled={disabled || !files}
      onClick={(e) => setEditor({ target: e.currentTarget, path: name, cloud: { space, version: null } })}>
      {t("centralStorage.newText")}
    </Button>}
    {editor && <Suspense fallback={<p role="status">{t("centralStorage.busy")}</p>}>
      <Editor source={editor} health={health} close={(changed) => {
        setEditor(undefined);
        if (changed) { setName(""); void run(refresh); }
      }} />
    </Suspense>}
    {feedback && <p role="status">{feedback}</p>}
    {downloads.map((job) => <div key={job.id} className="flex flex-wrap items-center gap-2">
      <span>{t("centralStorage.resuming")} · {job.version.slice(0, 8)}</span>
      <Button data-testid="storage-stop-download" disabled={disabled}
        onClick={() => execute({ kind: "stopDownload", operation: job.id })}>{t("centralStorage.stopDownload")}</Button>
    </div>)}
    {!!drafts.length && <div className="space-y-2 rounded border border-ui-warning-border bg-ui-warning-surface p-2">
      <strong>{t("centralStorage.pending")}</strong>
      {drafts.map((v) => <div key={v.id} className="flex flex-wrap items-center gap-2">
        <span className="break-all">{v.path} · {stamp(v)}</span>
        {v.change.kind === "save" && <Button data-testid="storage-save-draft" disabled={disabled} onClick={() => execute({ kind: "exportPending", operation: v.id })}>{t("centralStorage.copy")}</Button>}
        <Button data-testid="storage-retry" disabled={disabled || !space.available} onClick={() => execute({ kind: "retry", operation: v.id })}>{t("centralStorage.retry")}</Button>
        <Button data-testid="storage-discard" disabled={disabled} onClick={() => execute({ kind: "discard", operation: v.id }, t("centralStorage.discardNote"))}>{t("centralStorage.discard")}</Button>
      </div>)}
    </div>}
    {files && !groups.size && <p className="text-[var(--taomni-text-muted)]">{t("centralStorage.empty")}</p>}
    {Array.from(groups, ([object, heads]) => {
      const parents = heads.map((v) => v.id);
      const current = heads[0];
      const conflict = heads.length > 1;
      const link = files?.links?.find((item) => item.object === object);
      const issue = health?.linkErrors?.[object];
      return <div key={object} data-testid="storage-file" className="space-y-2 rounded-md border border-[var(--taomni-card-border)] p-3">
        {conflict && <p role="alert" data-testid="storage-conflict">{t("centralStorage.conflict")}</p>}
        {heads.map((v) => <div key={v.id} className="space-y-2">
          <strong className="break-all">{v.path}</strong>
          {v.queued && <p data-testid="storage-file-queued">{t("centralStorage.queuedFile")}</p>}
          <p className="text-[var(--taomni-text-muted)]">{v.deleted ? t("centralStorage.deleted") : (v.size ?? 0).toLocaleString() + " B"} · {stamp(v)}</p>
          <div className="flex flex-wrap gap-2">
            {!v.deleted && copy(v)}
            {edit(v, conflict)}
            {!conflict && !v.deleted && <>
              <Button data-testid="storage-save-next" disabled={disabled} onClick={() => execute({ kind: "import", object, path: v.path, parents })}>{t("centralStorage.next")}</Button>
              <Button data-testid="storage-move" disabled={disabled} onClick={() => rename(v)}>{t("centralStorage.move")}</Button>
            </>}
            {conflict && !v.deleted && <Button data-testid="storage-resolve" disabled={disabled} onClick={() => execute({ kind: "update", object, parents, path: v.path, change: { kind: "resolve", from: v.id } }, v.path + " · " + stamp(v) + "\n" + t("centralStorage.resolveNote"))}>{t("centralStorage.resolve")}</Button>}
          </div>
        </div>)}
        {!links ? null : link ? <div className="space-y-1">
          <p data-testid="storage-linked" className="select-text break-all">{t("centralStorage.linked")} · {link.path}</p>
          {issue && <p role="alert" className="text-ui-warning">{t("centralStorage." + issue)}</p>}
          <Button data-testid="storage-unlink" disabled={disabled} onClick={() => execute({ kind: "unlink", object }, t("centralStorage.unlinkHint"))}>
            {t("centralStorage.unlink")}
          </Button>
        </div> : !conflict && !current.queued && !current.deleted && <div className="flex flex-wrap gap-2">
          <Button data-testid="storage-link" disabled={disabled} onClick={() => execute(
            { kind: "link", object, version: current.id, existing: true }, t("centralStorage.linkHint"))}>{t("centralStorage.link")}</Button>
          <Button data-testid="storage-download-link" disabled={disabled || files?.offline} onClick={() => execute(
            { kind: "link", object, version: current.id, existing: false }, t("centralStorage.downloadLinkHint"))}>{t("centralStorage.downloadLink")}</Button>
        </div>}
        <div className="flex flex-wrap gap-2">
          <Button data-testid="storage-history" disabled={!versions || disabled} onClick={() => history?.object === object ? setHistory(undefined) : loadHistory(object)}>{t(history?.object === object ? "centralStorage.close" : "centralStorage.history")}</Button>
          {(!current.deleted || conflict) && <Button data-testid="storage-delete" disabled={disabled} onClick={() => execute({ kind: "update", object, path: current.path, parents, change: { kind: "remove" } }, current.path + "\n" + t("centralStorage.deleteNote"))}>{t("centralStorage.remove")}</Button>}
        </div>
        {history?.object === object && <section data-testid="storage-versions" className="space-y-2 border-t border-[var(--taomni-card-border)] pt-2">
          <strong>{t("centralStorage.history")}</strong>
          {history.versions.map((v) => <div key={v.id} className="flex flex-wrap items-center gap-2">
            <span className="break-all">{v.path} · {stamp(v)} · {v.writer.slice(0, 8)} · {v.deleted ? t("centralStorage.deleted") : (v.size ?? 0).toLocaleString() + " B"}</span>
            {parents.includes(v.id) && <strong>{t("centralStorage.current")}</strong>}
            {!v.deleted && copy(v)}
            {edit(v, true)}
            {!conflict && !v.deleted && current.id !== v.id &&
              <Button data-testid="storage-restore" disabled={disabled} onClick={() => execute({ kind: "update", object, parents, path: current.path, change: { kind: "restore", from: v.id } }, current.path + "\n" + stamp(current) + " ← " + stamp(v) + "\n" + t("centralStorage.restoreNote"))}>{t("centralStorage.restore")}</Button>}
          </div>)}
          {history.more && <Button data-testid="storage-more" disabled={disabled} onClick={() => loadHistory(object, true)}>{t("centralStorage.more")}</Button>}
        </section>}
      </div>;
    })}
    {space.available && <details>
      <summary className="cursor-pointer text-[var(--taomni-text-muted)]">{t("centralStorage.diagnostics")}</summary>
      <div className="mt-2 flex flex-wrap gap-2">
        <Button data-testid="storage-probe" disabled={disabled} onClick={() => probe(false)}>{t("centralStorage.probe")}</Button>
        <Button data-testid="storage-probe-large" disabled={disabled} onClick={() => probe(true)}>{t("centralStorage.multipart")}</Button>
      </div>
    </details>}
  </div>;
}
