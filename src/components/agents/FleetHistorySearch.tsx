import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  allowedQuery, compatibleIndexes, historyBinding, historyRequest, historySources, sameHistoryIndex, sameIndex, searchable,
  type HistoryBinding, type HistoryHits, type HistoryIndex,
  type HistorySnapshot, type HistorySource,
} from "../../lib/orchestration/historySearch";
import { useHistoryIndexAccess, type HistoryTarget } from "./useHistoryIndexAccess";
import { Button } from "../ui/Button";
import { FleetHistoryModes } from "./FleetHistoryModes";
import { FleetHistoryMatches, HistoryNavigation, type HistoryWindow } from "./FleetHistoryMatches";

type Action = "status" | "start" | "continue" | "forget" | "query";
const labels = {
  objective: "orchestration.indexObjective",
  tasks: "orchestration.indexTasks",
  events: "orchestration.indexEvents",
  sessions: "orchestration.indexSessions",
} as const;
const states = {
  ready: "orchestration.indexReady",
  partial: "orchestration.indexPartial",
  limited: "orchestration.indexLimited",
  stale: "orchestration.indexStale",
} as const;

function failureMessage(error: unknown) {
  switch (error) {
    case "orch.error.historyIndexChanged": return "orchestration.indexChanged";
    case "orch.error.historyNotGranted":
    case "orch.error.vaultLocked": return "orchestration.indexDenied";
    case "orch.error.historyIndexCapacity": return "orchestration.indexCapacity";
    case "orch.error.invalidQuery": return "orchestration.indexInvalid";
    default: return "orchestration.indexFailed";
  }
}

function Matches({ results, runId, verify, changed }: {
  results: HistoryHits[]; runId: string; verify(): Promise<void>; changed(): void;
}) {
  const t = useT();
  return <div data-testid="fleet-index-results" role="status" className="space-y-2">
    {results.every((row) => !row.entities.length) && <p>{t("orchestration.indexEmpty")}</p>}
    {results.map((row) => <div key={row.indexRef}>
      <p>{t("orchestration.indexFound", { source: t(labels[row.source]), count: row.entities.length })}</p>
      <FleetHistoryMatches hits={row} mode="index" member={1} runId={runId} verify={verify} changed={changed} />
      {row.more && <p>{t("orchestration.indexMore")}</p>}
    </div>)}
  </div>;
}

export function FleetHistorySearch({ busy, pending, onClose, ...target }: HistoryTarget & HistoryWindow) {
  const access = useHistoryIndexAccess(target);
  if (!access) return null;
  return <HistoryNavigation key={access.revision} busy={busy} pending={pending} onClose={onClose} signal={access.controller.signal}>
    <IndexPanel {...target} signal={access.controller.signal} />
  </HistoryNavigation>;
}

function IndexPanel({ runId, generation, epoch, signal }: HistoryTarget & { signal: AbortSignal }) {
  const t = useT();
  const [indexes, setIndexes] = useState<HistoryIndex[]>();
  const verified = useRef<HistoryIndex[]>([]);
  const [source, setSource] = useState<HistorySource>("objective");
  const [selection, setSelection] = useState<HistoryBinding[]>([]);
  const [results, setResults] = useState<HistoryHits[]>();
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState(false);
  const [validated, setValidated] = useState("");
  const [busy, setBusy] = useState<Action>();
  const [building, setBuilding] = useState(false);
  const [pausing, setPausing] = useState(false);
  const [error, setError] = useState<ReturnType<typeof failureMessage>>();
  const pending = useRef(false);
  const pause = useRef(false);
  const origin = useRef<HTMLElement | null>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const resume = useRef<HTMLButtonElement>(null);
  const mounted = useRef(false);
  const inputHint = useId();
  const index = indexes?.find((item) => item.source === source);
  const available = indexes?.filter(searchable) ?? [];
  const selected = available.filter((row) => selection.some((entry) => sameHistoryIndex(row, entry)));
  const invalid = (validated === query && !!query && !allowedQuery(query)) || error === "orchestration.indexInvalid";

  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  useLayoutEffect(() => {
    if (busy || !origin.current) return;
    const button = origin.current;
    origin.current = null;
    const doc = button.ownerDocument;
    if (doc.activeElement !== doc.body && doc.activeElement !== button && doc.activeElement?.isConnected) return;
    const target = button.isConnected && !button.matches(":disabled") ? button : resume.current ?? refresh.current;
    target?.focus({ preventScroll: true });
  }, [busy]);
  useEffect(() => {
    if (editing) return;
    // Keep validation local. Search text leaves the input only on explicit submission.
    const timer = setTimeout(() => setValidated(query), 150);
    return () => clearTimeout(timer);
  }, [query, editing]);

  function live() {
    return mounted.current && !signal.aborted;
  }

  function accept(snapshot: HistorySnapshot) {
    // A loop can fetch another page before React renders the previous
    // one. Check all sources against the last accepted metadata first.
    if (!compatibleIndexes(verified.current, snapshot.indexes)) throw "orch.error.historyIndexChanged";
    const rows = snapshot.indexes.map((row) => Object.freeze({ ...row }));
    verified.current = rows;
    setIndexes(rows);
    setSelection((old) => old.filter((entry) => rows.some((item) =>
      searchable(item) && sameHistoryIndex(item, entry))));
    setResults(snapshot.results ?? undefined);
  }

  async function operate(action: Action, element: HTMLElement) {
    if (pending.current || !live()) return;
    if (action === "query" && (!selected.length || !allowedQuery(query) || editing || invalid)) return;
    if (action === "continue" && index?.state !== "partial") return;
    if (action === "forget" && !index) return;
    const context = { runId, generation };
    pending.current = true;
    origin.current = element.ownerDocument.activeElement === element ? element : null;
    pause.current = false;
    setBusy(action);
    setError(undefined);
    setResults(undefined);
    try {
      if (action === "query") {
        const response = await historyRequest(context, { type: "query", query, indexes: selected.map(historyBinding) });
        if (live()) accept(response);
        return;
      }
      if (action === "status") {
        const response = await historyRequest(context, { type: "status" });
        if (live()) accept(response);
        return;
      }
      if (action === "start" || action === "forget") {
        const deleting = action === "forget";
        const ok = await confirmAppDialog({
          signal,
          title: t("orchestration.runSearch"),
          message: t(deleting ? "orchestration.indexDeletion" : "orchestration.indexQuestion", {
            source: t(labels[source]), run: runId,
          }),
          danger: deleting || !!index,
          confirmLabel: t(deleting ? "orchestration.indexDelete" : "orchestration.indexConfirm"),
        });
        if (!ok || !live()) return;
      }
      if (action === "forget" && index) {
        const response = await historyRequest(context, {
          type: "forget", current: historyBinding(index), confirmed: true,
        }, index);
        if (live()) accept(response);
        return;
      }
      setBuilding(true);
      let current = index;
      if (action === "start") {
        const response = await historyRequest(context, {
          type: "start", source, confirmed: true, ...(index ? { previous: historyBinding(index) } : {}),
        }, index);
        if (!live()) return;
        accept(response);
        current = response.indexes.find((item) => item.source === source);
      }
      while (current?.state === "partial" && !pause.current && live()) {
        const response = await historyRequest(context, { type: "continue", current: historyBinding(current) }, current);
        if (!live()) return;
        accept(response);
        current = response.indexes.find((item) => item.source === source);
      }
    } catch (reason) {
      if (!live()) return;
      const message = failureMessage(reason);
      setError(message);
      if (message !== "orchestration.indexInvalid") {
        setIndexes(undefined);
        setSelection([]);
        setQuery("");
      }
    } finally {
      pending.current = false;
      if (mounted.current) {
        setBusy(undefined);
        setBuilding(false);
        setPausing(false);
      }
    }
  }

  function changeQuery(text: string) {
    setQuery(text);
    setResults(undefined);
    setError(undefined);
  }

  async function verifyMatches() {
    if (!live() || pending.current || !selected.length) throw new Error();
    const snapshot = await historyRequest({ runId, generation }, { type: "status" });
    if (!live() || pending.current || !compatibleIndexes(verified.current, snapshot.indexes)
      || !selected.every((index) => snapshot.indexes.some((row) => sameIndex(row, index)))) throw new Error();
  }

  function changed() {
    setResults(undefined);
    setIndexes(undefined);
    setSelection([]);
    setQuery("");
    setError("orchestration.indexChanged");
    refresh.current?.focus();
  }

  return <section className="space-y-2 rounded border border-[var(--taomni-card-border)] p-3">
    <h3 className="font-medium">{t("orchestration.runSearch")}</h3>
    <Button ref={refresh} data-testid="fleet-index-open" busy={busy === "status"} disabled={!!busy}
      onClick={(e) => void operate("status", e.currentTarget)}>
      {t(indexes ? "orchestration.indexRefresh" : "orchestration.indexOpen")}
    </Button>
    {indexes && <>
      <p className="text-[var(--taomni-text-muted)]">{t("orchestration.indexPrivacy")}</p>
      <label className="block">{t("orchestration.indexSource")}
        <select className="taomni-input w-full" data-testid="fleet-index-source" disabled={!!busy} value={source}
          onChange={(e) => { setSource(e.target.value as HistorySource); setResults(undefined); }}>
          {historySources.map((item) => <option value={item} key={item}>{t(labels[item])}</option>)}
        </select>
      </label>
      <p data-testid="fleet-index-status" role="status">
        {index ? t("orchestration.indexCounts", { status: t(index.state === "partial" && building
          ? "orchestration.indexBuilding" : states[index.state]), count: index.indexed, excluded: index.excluded })
          : t(building ? "orchestration.indexBuilding" : "orchestration.indexMissing")}
      </p>
      <div className="flex flex-wrap gap-2">
        <Button data-testid="fleet-index-build" busy={busy === "start"} disabled={!!busy}
          onClick={(e) => void operate("start", e.currentTarget)}>
          {t(index && busy !== "start" ? "orchestration.indexReplace" : "orchestration.indexBuild")}
        </Button>
        {index?.state === "partial" && <Button data-testid="fleet-index-resume" ref={resume}
          busy={busy === "continue"} disabled={!!busy} onClick={(e) => void operate("continue", e.currentTarget)}>
          {t("orchestration.indexResume")}
        </Button>}
        {building && <Button data-testid="fleet-index-pause" busy={pausing}
          onClick={(e) => { origin.current = e.currentTarget; pause.current = true; setPausing(true); }}>
          {t(pausing ? "orchestration.indexPausing" : "orchestration.indexPause")}
        </Button>}
        {index && <Button variant="danger" data-testid="fleet-index-forget" busy={busy === "forget"}
          disabled={!!busy} onClick={(e) => void operate("forget", e.currentTarget)}>
          {t("orchestration.indexForget")}
        </Button>}
      </div>
    </>}
    {available.length > 0 && <fieldset className="space-y-2" disabled={!!busy}>
      <legend>{t("orchestration.indexTarget")}</legend>
      <p>{t("orchestration.indexSelect")}</p>
      {available.map((row) => <label className="flex min-h-6 items-center gap-2" key={row.indexRef}>
        <input className="taomni-checkbox" type="checkbox" data-testid={`fleet-index-select-${row.source}`}
          checked={selected.includes(row)} onChange={(e) => {
            setSelection(e.target.checked ? [...selection, historyBinding(row)] : selection.filter((i) => i.source !== row.source));
            setResults(undefined);
          }} />
        {t(labels[row.source])} · {t(states[row.state])}
      </label>)}
      <label className="block">{t("orchestration.indexQuery")}
        <input type="search" className="taomni-input w-full" autoComplete="off" spellCheck={false}
          data-testid="fleet-index-query" value={query} aria-describedby={inputHint} aria-invalid={invalid}
          onCompositionStart={() => setEditing(true)} onCompositionEnd={() => setEditing(false)}
          onChange={(e) => changeQuery(e.target.value)}
          onKeyDown={(e) => {
            if (editing || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) {
              // Some WebViews clear isComposing before compositionend.
              // Keep the IME default without dismissing the parent dialog.
              if (e.key === "Escape" || e.key === "Enter") e.stopPropagation();
              return;
            }
            if (e.key === "Escape" && query) {
              e.preventDefault();
              changeQuery("");
            } else if (e.key === "Enter") {
              e.preventDefault();
              if (!e.repeat) void operate("query", e.currentTarget);
            }
          }} />
      </label>
      <p id={inputHint} className={invalid ? "text-[var(--taomni-danger)]" : "text-[var(--taomni-text-muted)]"}>
        {t(invalid ? "orchestration.indexInvalid" : "orchestration.indexQueryHint")}
      </p>
      <Button data-testid="fleet-index-submit" busy={busy === "query"} disabled={!selected.length || !allowedQuery(query) || editing || invalid}
        onClick={(e) => void operate("query", e.currentTarget)}>{t("orchestration.indexSubmit")}</Button>
      {results && <Matches results={results} runId={runId} verify={verifyMatches} changed={changed} />}
    </fieldset>}
    {index && searchable(index) && !busy && <FleetHistoryModes
      generation={generation} epoch={epoch} runId={runId} anchor={index} sourceLabel={t(labels[index.source])} />}
    {error && error !== "orchestration.indexInvalid"
      && <p data-testid="fleet-index-error" role="alert" className="text-[var(--taomni-danger)]">{t(error)}</p>}
  </section>;
}
