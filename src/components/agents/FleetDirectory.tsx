import { useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { readDirectory, safeDirectory, type DirectoryPage, type DirectoryTarget } from "../../lib/orchestration/fileList";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

function active(target: DirectoryTarget, state: ReturnType<typeof useOrchestrationStore.getState>) {
  const task = state.tasks.find((row) => row.id === target.taskId);
  return state.connected && state.windowLabel === "main" && state.page === "feed"
    && state.selectedTaskId === target.taskId && state.capabilities.includes("fs.list")
    && state.runs.some((item) => item.id === target.runId && item.state === "active")
    && task?.runId === target.runId && task.activeDispatchId === target.dispatchId
    && task.dispatchState === "active" && !task.planOnly && task.requestedScope?.includes("worktree:read")
    && task.requestedScope.includes("fs.list");
}

export function FleetDirectory(target: DirectoryTarget) {
  const generation = useOrchestrationStore((s) => s.generation);
  const allowed = useOrchestrationStore((s) => active(target, s));
  const epoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.state === "locked" || s.transitionPending || s.requiresUnlock);
  if (!allowed || locked) return null;
  return <Listing key={JSON.stringify([target, generation, epoch])} target={target} generation={generation} epoch={epoch} />;
}

function Listing({ target, generation, epoch }: { target: DirectoryTarget; generation: string; epoch: number }) {
  const t = useT();
  const id = useId();
  const [path, setPath] = useState(".");
  const [page, setPage] = useState<DirectoryPage>();
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const attempt = useRef(0);
  const pending = useRef(false);
  const composing = useRef(false);
  const input = useRef<HTMLInputElement>(null);
  const summary = useRef<HTMLParagraphElement>(null);
  const read = useRef<HTMLButtonElement>(null);
  const valid = safeDirectory(path);

  useLayoutEffect(() => () => { attempt.current += 1; }, []);
  useLayoutEffect(() => {
    if (busy) return;
    if (page) summary.current?.focus({ preventScroll: true });
    else if (failed) read.current?.focus({ preventScroll: true });
  }, [page, failed, busy]);

  function current() {
    const s = useOrchestrationStore.getState();
    const vault = useVaultStore.getState();
    return s.generation === generation && active(target, s) && vault.securityEpoch === epoch
      && !vault.requiresUnlock && vault.state !== "locked" && !vault.transitionPending;
  }

  function clear() {
    attempt.current += 1;
    pending.current = false;
    setPage(undefined);
    setFailed(false);
    setBusy(false);
    input.current?.focus({ preventScroll: true });
  }

  async function load(offset?: number) {
    if (pending.current || !valid || !current() || composing.current) return;
    const prior = offset === undefined ? undefined : page;
    if (offset !== undefined && (!prior || (offset !== prior.nextOffset && offset !== prior.offset - 32))) return;
    const token = ++attempt.current;
    pending.current = true;
    setBusy(true);
    setFailed(false);
    try {
      const response = await readDirectory({ ...target, path, ...(offset ? { offset, review: prior?.review } : {}) });
      if (attempt.current !== token || !current()) return;
      if (!response || (prior && response.review !== prior.review)) throw new Error();
      setPage(response);
    } catch {
      if (attempt.current === token && current()) {
        setPage(undefined);
        setFailed(true);
      }
    } finally {
      if (attempt.current === token) {
        pending.current = false;
        setBusy(false);
      }
    }
  }

  return <div className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-2">
    <label className="block" htmlFor={id}>{t("orchestration.directoryLabel")}</label>
    <input ref={input} id={id} data-testid="fleet-directory-path" className="taomni-input w-full"
      value={path} type="text" aria-invalid={!valid} aria-describedby={id + "-hint"}
      autoComplete="off" spellCheck={false} dir="ltr"
      onCompositionStart={() => { composing.current = true; }}
      onCompositionEnd={() => { composing.current = false; }}
      onChange={(event) => { clear(); setPath(event.target.value); }}
      onKeyDown={(event) => {
        if (composing.current || event.nativeEvent.isComposing || event.keyCode === 229) return;
        if (event.key === "Escape" && (page || failed || busy)) {
          event.preventDefault();
          event.stopPropagation();
          clear();
        } else if (event.key === "Enter") {
          event.preventDefault();
          event.stopPropagation();
          if (!event.repeat) void load();
        }
      }} />
    <p id={id + "-hint"} className="text-[var(--taomni-text-muted)]">
      {t(valid ? "orchestration.directoryHint" : "orchestration.directoryBadPath")}
    </p>
    <div className="flex flex-wrap gap-2">
      <Button ref={read} data-testid="fleet-directory-read" busy={busy} disabled={!valid || busy} onClick={() => void load()}>
        {t("orchestration.directoryRead")}
      </Button>
      {(busy || failed || page) && <Button data-testid="fleet-directory-clear" onClick={clear}>
        {t("orchestration.directoryClear")}
      </Button>}
    </div>
    {failed && <p data-testid="fleet-directory-error" role="alert">{t("orchestration.directoryUnavailable")}</p>}
    {page && <div aria-busy={busy} className="space-y-2">
      <p ref={summary} role="status" tabIndex={-1} data-testid="fleet-directory-summary">
        {page.entries.length ? t("orchestration.directoryStatus", { page: page.offset / 32 + 1, count: page.entries.length })
          : t("orchestration.directoryEmpty")}
      </p>
      {!!page.entries.length && <ul className="max-h-56 overflow-auto" tabIndex={0} data-testid="fleet-directory-rows"
        aria-label={t("orchestration.directoryLabel")}>
        {page.entries.map((entry) => <li className="flex items-start justify-between gap-2" key={entry.name}>
          <bdi className="min-w-0 whitespace-pre-wrap break-all font-mono">{entry.name}</bdi>
          <span className="shrink-0 text-[var(--taomni-text-muted)]">
            {t(entry.kind === "directory" ? "orchestration.directoryFolder" : "orchestration.directoryFile")}
          </span>
        </li>)}
      </ul>}
      {(page.nextOffset !== null || page.offset > 0) && <div className="flex flex-wrap gap-2">
        <Button data-testid="fleet-directory-previous" disabled={busy || !page.offset}
          onClick={() => void load(page.offset - 32)}>{t("orchestration.directoryPrevious")}</Button>
        <Button data-testid="fleet-directory-next" disabled={busy || page.nextOffset === null}
          onClick={() => { if (page.nextOffset !== null) void load(page.nextOffset); }}>{t("orchestration.directoryNext")}</Button>
      </div>}
    </div>}
  </div>;
}
