import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { comparisonRun, sameRun, type ComparisonMember, type ComparisonRun } from "../../lib/orchestration/historyComparison";
import { historySources, type HistoryIndex } from "../../lib/orchestration/historySearch";
import { sourceWords, type SourceChoice } from "../../lib/orchestration/historySourceGroup";
import type { OrchestrationRun } from "../../lib/orchestration/ipc";
import { ThemedSelect } from "../ThemedSelect";
import { Button } from "../ui/Button";
import { useHistorySourceReview } from "./useHistorySourceReview";
import { FleetHistoryMatches } from "./FleetHistoryMatches";

const names = {
  objective: "orchestration.indexObjective",
  tasks: "orchestration.indexTasks",
  events: "orchestration.indexEvents",
  sessions: "orchestration.indexSessions",
} as const;

interface Props {
  first: ComparisonRun;
  anchor: HistoryIndex;
  runs: OrchestrationRun[];
  subscription: string;
  project: string;
  generation: string;
  epoch: number;
}

function candidates(runs: OrchestrationRun[], first: ComparisonRun, project: string) {
  const seen = new Set<string>();
  const duplicate = new Set<string>();
  for (const run of runs) {
    if (seen.has(run.id)) duplicate.add(run.id);
    seen.add(run.id);
  }
  return runs.filter((run) => run.projectId === project && run.id !== first.runId && !duplicate.has(run.id))
    .map(comparisonRun).filter((run): run is ComparisonRun => !!run);
}

export function FleetHistorySources({ first, anchor, runs, subscription, project, generation, epoch }: Props) {
  const t = useT();
  const [peers, setPeers] = useState<SourceChoice[]>([]);
  const [id, setId] = useState("");
  const [source, setSource] = useState("");
  const [text, setText] = useState("");
  const [checked, setChecked] = useState("");
  const [composing, setComposing] = useState(false);
  const resetSelection = useCallback(() => {
    setPeers([]);
    setText("");
    setId("");
    setSource("");
    setComposing(false);
  }, []);
  const { view, phase, issue, discard, preview, decide, verifyMatches } = useHistorySourceReview(epoch, resetSelection);
  const input = useRef<HTMLInputElement>(null);
  const focus = useRef<HTMLElement | null>(null);
  const help = useId();
  const alert = useId();
  const entries: SourceChoice[] = [{ run: first, source: anchor.source }, ...peers];
  const pool = candidates(runs, first, project);
  const unused = pool.filter((row) => !peers.some((item) => item.run.runId === row.runId));
  const available = historySources.filter((key) => !entries.some((item) => item.source === key));
  const peer = unused.find((row) => row.runId === id);
  const kind = available.find((key) => key === source);
  const intact = peers.every(({ run }) => pool.some((row) => sameRun(row, run)));
  const editable = !!available.length && !!unused.length;
  const valid = !composing && sourceWords(text);
  const invalid = issue === "sourcesInvalid" || (!!text && !composing && checked === text && !valid);
  const ready = valid && !invalid && !id && !source && peers.length > 0 && intact;
  const next = view?.members[view.approvedCount];

  useLayoutEffect(() => {
    if (!intact) {
      resetSelection();
      discard("sourcesChanged");
    } else if (id && !peer) {
      setId("");
      setSource("");
    }
  }, [discard, resetSelection, id, peer, intact]);

  useLayoutEffect(() => {
    if (!focus.current || phase) return;
    const origin = focus.current;
    focus.current = null;
    const doc = origin.ownerDocument;
    if (doc.activeElement !== doc.body && doc.activeElement !== origin && doc.activeElement?.isConnected) return;
    const target = origin.isConnected && !origin.matches(":disabled") ? origin : input.current;
    target?.focus({ preventScroll: true });
  }, [phase, view]);

  useEffect(() => {
    if (composing) return;
    const timer = setTimeout(() => setChecked(text), 150);
    return () => clearTimeout(timer);
  }, [text, composing]);

  function identify(run: ComparisonRun) {
    const state = t(run.state === "active" ? "orchestration.groupActive" : "orchestration.groupSettled");
    return [run.runId, state, new Date(run.createdAtMs).toLocaleString()].join(" · ");
  }

  function summary({ run, index }: ComparisonMember) {
    return [t(names[index.source]), identify(run), index.indexRef,
      t("orchestration.groupVersion", { revision: index.revision }),
      t("orchestration.indexCounts", {
        status: t(index.state === "limited" ? "orchestration.indexLimited" : "orchestration.indexReady"),
        count: index.indexed, excluded: index.excluded,
      })].join(" · ");
  }

  function clear() {
    discard();
    resetSelection();
    focus.current = input.current;
    if (!phase) input.current?.focus({ preventScroll: true });
  }

  function changePeer(value: string) {
    discard();
    setId(value);
  }

  function updatePeers(next: SourceChoice[]) {
    discard();
    setPeers(next);
    setId("");
    setSource("");
  }

  function inspect(origin: HTMLElement) {
    if (!ready || phase || view) return;
    focus.current = origin;
    void preview({
      caller: { generation, runId: first.runId, subscriptionId: subscription, context: crypto.randomUUID() },
      query: text, selection: { projectId: project, entries, anchor },
    });
  }

  function approve(origin: HTMLElement) {
    if (!next || !view || phase || !ready) return;
    focus.current = origin;
    void decide(text, t("orchestration.sourcesQuestion", {
      query: text, step: view.approvedCount + 1, total: view.members.length, target: summary(next),
      order: view.members.map(({ run, index }) => t(names[index.source]) + " · " + run.runId).join("\n"),
    }));
  }

  const options = [{ value: "", label: t("orchestration.groupPick") },
    ...unused.map((run) => ({ value: run.runId, label: identify(run) }))];

  return <section data-testid="fleet-sources-panel" aria-busy={!!phase}
    className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3">
    <h4 className="font-medium">{t("orchestration.sourcesTitle")}</h4>
    <p>{t("orchestration.sourcesPolicy")}</p>
    <fieldset className="min-w-0 space-y-2" disabled={!!phase}>
      <legend>{t("orchestration.sourcesOrder")}</legend>
      <ol data-testid="fleet-sources-order" className="list-inside list-decimal break-all">
        {entries.map((row) => <li key={row.run.runId}>{t(names[row.source])} · {identify(row.run)}</li>)}
      </ol>
      {!pool.length && <p>{t("orchestration.groupNone")}</p>}
      {options.length <= 12 ? <label className="block">{t("orchestration.groupPeer")}
        <select data-testid="fleet-sources-peer" value={peer?.runId ?? ""} className="taomni-input w-full"
          disabled={!editable} onChange={(e) => changePeer(e.target.value)}>
          {options.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
        </select>
      </label> : <div>{t("orchestration.groupPeer")}
        <ThemedSelect testId="fleet-sources-peer" label={t("orchestration.groupPeer")}
          options={options} value={peer?.runId ?? ""} onChange={changePeer} disabled={!editable || !!phase} />
      </div>}
      <label className="block">{t("orchestration.sourcesOther")}
        <select data-testid="fleet-sources-source" value={kind ?? ""} className="taomni-input w-full"
          disabled={!editable} onChange={(e) => { discard(); setSource(e.target.value); }}>
          <option value="">{t("orchestration.sourcesPick")}</option>
          {available.map((key) => <option key={key} value={key}>{t(names[key])}</option>)}
        </select>
      </label>
      <div className="flex flex-wrap gap-2">
        <Button data-testid="fleet-sources-add" disabled={!peer || !kind || !editable}
          onClick={() => { if (peer && kind) updatePeers([...peers, { run: peer, source: kind }]); }}>
          {t("orchestration.sourcesAdd")}
        </Button>
        <Button data-testid="fleet-sources-remove" disabled={!peers.length}
          onClick={() => updatePeers(peers.slice(0, -1))}>{t("orchestration.sourcesRemove")}</Button>
      </div>
      {(id || source) && <p role="status">{t("orchestration.sourcesPending")}</p>}
      <label className="block">{t("orchestration.sourcesWords")}
        <input ref={input} type="search" spellCheck={false} autoComplete="off" className="taomni-input w-full"
          data-testid="fleet-sources-query" aria-describedby={help} value={text} aria-invalid={invalid}
          aria-errormessage={invalid ? alert : undefined}
          onChange={(e) => { discard(); setText(e.target.value); }}
          onCompositionStart={() => { discard(); setComposing(true); }}
          onCompositionEnd={() => setComposing(false)}
          onKeyDown={(e) => {
            if (composing || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) {
              if (e.key === "Escape" || e.key === "Enter") e.stopPropagation();
              return;
            }
            if (e.key === "Escape" && text) {
              e.preventDefault();
              e.stopPropagation();
              clear();
            }
            if (e.key === "Enter") {
              e.preventDefault();
              e.stopPropagation();
              if (!e.repeat) inspect(e.currentTarget);
            }
          }} />
      </label>
      <p id={help} className="text-[var(--taomni-text-muted)]">{t("orchestration.sourcesHint")}</p>
      {view && intact && <div data-testid="fleet-sources-review" role="status" className="space-y-2 break-all">
        <p>{t("orchestration.sourcesProgress", { query: text, approved: view.approvedCount, total: entries.length })}</p>
        <ol className="list-inside list-decimal">
          {view.members.map((entry) => <li key={entry.index.indexRef}>{summary(entry)}</li>)}
        </ol>
      </div>}
      {!view && <Button data-testid="fleet-sources-review-open" busy={phase === "preview"} disabled={!ready}
        onClick={(e) => inspect(e.currentTarget)}>{t("orchestration.sourcesPreview")}</Button>}
      {view && next && <Button data-testid="fleet-sources-approve" busy={phase === "approve"} disabled={!ready}
        onClick={(e) => approve(e.currentTarget)}>
        {t("orchestration.sourcesConfirm", { source: t(names[next.index.source]) })}
      </Button>}
    </fieldset>
    <Button data-testid="fleet-sources-clear" onClick={clear}>
      {t(phase || (view && !view.results) ? "orchestration.sourcesCancel" : "orchestration.sourcesClear")}
    </Button>
    {(issue || invalid) && <p role="alert" id={alert} data-testid="fleet-sources-error"
      className="text-[var(--taomni-danger)]">{t(invalid ? "orchestration.sourcesInvalid"
        : issue === "sourcesUnavailable" ? "orchestration.sourcesUnavailable"
          : issue === "sourcesLost" ? "orchestration.sourcesLost" : "orchestration.sourcesChanged")}</p>}
    {view?.results && intact && <div data-testid="fleet-sources-results" role="status" className="space-y-2">
      <p>{t("orchestration.sourcesTotal", {
        count: view.results.reduce((sum, row) => sum + row.hits.entities.length, 0),
      })}</p>
      {view.results.map(({ runId, hits }, index) => <div key={runId} className="break-all">
        <p>{t("orchestration.indexFound", { source: t(names[hits.source]), count: hits.entities.length })} · {runId}</p>
        {!hits.entities.length && <p>{t("orchestration.indexEmpty")}</p>}
        <FleetHistoryMatches mode="sources" hits={hits} member={index + 1} runId={runId}
          verify={verifyMatches} changed={() => { focus.current = input.current; discard("sourcesChanged"); }} />
        {hits.more && <p>{t("orchestration.sourcesMore")}</p>}
      </div>)}
    </div>}
  </section>;
}
